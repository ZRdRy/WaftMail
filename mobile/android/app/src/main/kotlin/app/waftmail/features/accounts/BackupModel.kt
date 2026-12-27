package app.waftmail.features.accounts

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.CoreError
import app.waftmail.core.CoreEvent
import app.waftmail.core.WebDavAction
import app.waftmail.core.WebDavCertificate
import app.waftmail.core.WebDavChoice
import app.waftmail.core.WebDavCredentialStatus
import app.waftmail.core.WebDavPreview
import app.waftmail.core.WebDavPreviewItem
import app.waftmail.core.WebDavStatus
import app.waftmail.stores.app
import app.waftmail.ui.pluralText
import kotlinx.coroutines.launch

/** The form for a drive: what is typed is in its fields. */
@Stable
class WebDavEntry {
    val folder = TextFieldState(WebDavDrive.Nutstore.folder)
    val user = TextFieldState()
    val password = TextFieldState()
    val passphrase = TextFieldState()
    private var chosen by mutableStateOf(WebDavDrive.Nutstore)

    var form: WebDavForm
        get() = WebDavForm(chosen, folder.words, user.words, password.words, passphrase.words)
        set(value) {
            chosen = value.drive
            folder.words = value.folder
            user.words = value.user
            password.words = value.password
            passphrase.words = value.passphrase
        }
}

/**
 * Keeping the mailboxes' set-up on a WebDAV drive: connecting to it, deciding what changes, and what is
 * known of the last sync. The mail code encrypts, reads and writes the file.
 */
@Stable
class BackupModel {
    enum class Work { Connecting, Applying, Syncing, Disconnecting }

    /** What syncing would change, with the versions chosen where two devices disagree. */
    @Immutable
    data class Plan(
        val preview: WebDavPreview,
        /** The first sync with this folder. */
        val isFirst: Boolean,
        val choices: Map<String, WebDavChoice> = emptyMap(),
    ) {
        val conflicts: List<WebDavPreviewItem> get() = items(WebDavAction.Conflict)
        val undecided: Int get() = conflicts.count { it.id !in choices }

        fun items(action: WebDavAction) = preview.items.filter { it.action == action }
    }

    /** `null` until it is known. */
    var status by mutableStateOf<WebDavStatus?>(null)
        private set
    var passwords by mutableStateOf<WebDavCredentialStatus?>(null)
        private set
    var work by mutableStateOf<Work?>(null)
        private set
    val job = SheetJob()

    /** The same for the backup of the logins. */
    val loginJob = SheetJob()

    /** The sheet about them that is open. */
    var loginStep by mutableStateOf<LoginStep?>(null)

    val entry = WebDavEntry()

    /** The certificate a device at home made for itself, for the user to look at. */
    var certificate by mutableStateOf<WebDavCertificate?>(null)

    private var offered by mutableStateOf<Plan?>(null)

    /** The mail code waits for the decision until it is told one way or the other. */
    var plan: Plan?
        get() = offered
        set(value) {
            val last = offered?.preview?.token
            offered = value
            if (last != null && last != value?.preview?.token) cancel(last)
        }

    /** The address that was filled in when the user trusted a certificate, and its fingerprint. */
    private var trusted: Pair<String, String>? = null

    val isConnected: Boolean get() = status?.url != null

    /** Mailboxes that came without their password. */
    val waiting: List<Account> get() = app.accounts.filter(app::isLockedOut)

    suspend fun load() {
        runCatching { app.core.webDavStatus() }.onSuccess { status = it }
        runCatching { app.core.webDavPasswords() }.onSuccess { passwords = it }
    }

    /**
     * Asks the drive what is there, or returns the field that still needs something. [isRestoring]: there
     * has to be something to get back.
     */
    fun connect(isRestoring: Boolean): EntryField? {
        job.issue = null
        val form = entry.form
        val missing = form.missingField
        if (missing != null) {
            if (missing == EntryField.Passphrase && form.passphrase.isNotEmpty()) {
                job.issue = if (form.passphrase == form.password) {
                    ConnectionIssue(Phrase(R.string.choose_another_sync_passphrase), Phrase(R.string.it_cant_be_the_same_as))
                } else {
                    ConnectionIssue(Phrase(R.string.sync_passphrase_too_short), Phrase(R.string.use_at_least_12_characters))
                }
            }
            return missing
        }
        run(Work.Connecting) {
            val fingerprint = trusted?.takeIf { it.first == form.address }?.second
            val preview = try {
                app.core.previewWebDav(form.setup(fingerprint))
            } catch (error: CoreError) {
                if (fingerprint != null || "自己签发的证书，需要确认" !in error.words) throw error
                certificate = app.core.webDavCertificate(form.address)
                return@run
            }
            if (isRestoring && preview.items.isEmpty()) {
                cancel(preview.token)
                throw Obstacle(ConnectionIssue(Phrase(R.string.no_backup_here_yet), Phrase(R.string.this_folder_has_no_waft_backup)))
            }
            plan = Plan(preview, isFirst = true)
        }
        return null
    }

    /** From now on, only this certificate is accepted at the address that is filled in. */
    fun trust(certificate: WebDavCertificate, isRestoring: Boolean) {
        trusted = entry.form.address to certificate.fingerprint
        this.certificate = null
        connect(isRestoring)
    }

    fun apply(plan: Plan) = run(Work.Applying) {
        try {
            app.core.confirmWebDav(plan.preview.token, plan.choices)
            entry.form = WebDavForm()
            load()
            app.reload()
            announce()
        } finally {
            this.plan = null
        }
    }

    fun syncNow() = run(Work.Syncing) {
        val preview = app.core.syncWebDav()
        if (preview != null) {
            plan = Plan(preview, isFirst = false)
        } else {
            load()
            announce()
        }
    }

    fun disconnect() = run(Work.Disconnecting) {
        app.core.disconnectWebDav()
        load()
    }

    /** Goes on with a backup of the logins that was interrupted. If this phone no longer has the key, it is asked for. */
    fun finish(step: LoginStep) = loginJob.run(::explain) {
        val isDone = if (step == LoginStep.Retry) app.core.retryWebDavPasswords(null) else app.core.disableWebDavPasswords(null)
        load()
        if (!isDone) loginStep = step
    }

    /** Puts what went wrong with the drive into plain words. */
    fun explain(error: Throwable): ConnectionIssue = ConnectionIssue.readWebDav(error, status?.url ?: entry.form.address, isConnected, app.isOffline)

    private fun announce() = app.toasts.show(pluralText(R.plurals.mailboxes_synced, status?.accountCount ?: 0, status?.accountCount ?: 0), R.drawable.ic_cloud_upload)

    private fun cancel(token: String) {
        app.scope.launch { runCatching { app.core.cancelWebDav(token) } }
    }

    private fun run(work: Work, steps: suspend () -> Unit) {
        if (job.isRunning) return
        this.work = work
        job.run(::explain) {
            try {
                val host = HomeNetwork.host(status?.url ?: entry.form.address)
                if (work != Work.Disconnecting && !HomeNetwork.mayReach(host)) throw Obstacle(ConnectionIssue.NotAllowed)
                steps()
            } finally {
                this.work = null
            }
        }
    }

    /** Fills in the form for a scene and goes on from there. Returns whether the form is open. */
    fun show(scene: String): Boolean {
        val home = WebDavForm(WebDavDrive.Synology, "https://nas.local:5006/WaftMail/", Sample.user, Sample.password, Sample.passphrase)
        when (scene) {
            "backup-form" -> entry.form = Sample
            "backup-conflict" -> {
                entry.form = Sample.copy(folder = "https://dav.example.com/backup/")
                connect(isRestoring = false)
            }
            "backup-certificate" -> {
                entry.form = home
                connect(isRestoring = false)
            }
            "backup-network" -> {
                entry.form = home
                job.issue = ConnectionIssue.NotAllowed
            }
            else -> return false
        }
        return true
    }

    companion object {
        val Sample = WebDavForm(folder = "https://dav.example.com/WaftMail/", user = "yuan", password = "sample", passphrase = "wind in the willows")
    }
}

/** What the mail code reports on its own about the drive, for the pages that show it. */
object DriveWatch {
    /** Goes up when a sync in the background changed something. */
    var changes by mutableIntStateOf(0)
        private set

    init {
        app.onEvent { if (it == CoreEvent.AccountSyncChanged) changes++ }
    }
}
