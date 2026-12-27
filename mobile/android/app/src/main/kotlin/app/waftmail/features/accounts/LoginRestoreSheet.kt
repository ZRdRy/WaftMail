package app.waftmail.features.accounts

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.core.WebDavCredentialOutcome
import app.waftmail.core.WebDavCredentialRestore
import app.waftmail.core.WebDavCredentialRow
import app.waftmail.stores.app
import app.waftmail.ui.BlankState
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellIcon
import app.waftmail.ui.DateText
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.Haptic
import app.waftmail.ui.HoldSheet
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.plural
import app.waftmail.ui.str
import kotlinx.coroutines.launch

/** Signing in to many mailboxes at once with the logins another device has backed up. */
@Stable
private class LoginRestore(private val backup: BackupModel) {
    val key = TextFieldState()

    /** What the backup holds for this phone, before anything is signed in. */
    var found by mutableStateOf<WebDavCredentialRestore?>(null)
        private set
    var result by mutableStateOf<List<WebDavCredentialRow>?>(null)
        private set
    val job = SheetJob()
    private var isOpen = true

    /** Looks into the backup. Returns whether the key is missing for that. */
    fun look(): Boolean {
        val typed = RecoveryKey.within(key.words)
        if (typed.isEmpty()) return true
        job.run(backup::explain) {
            val found = app.core.previewWebDavRestore(typed)
            key.words = ""
            if (isOpen) this.found = found else found.token?.let(::cancel)
        }
        return false
    }

    fun restore() {
        val token = found?.token ?: return
        job.run(backup::explain) {
            found = found?.copy(token = null)
            try {
                result = app.core.confirmWebDavRestore(token)
            } catch (error: Exception) {
                // What was unsealed is spent either way: the key is needed again.
                found = null
                throw error
            }
            Haptic.success()
            app.reload()
            backup.load()
        }
    }

    fun leave() {
        isOpen = false
        found?.token?.let(::cancel)
    }

    private fun cancel(token: String) {
        app.scope.launch { runCatching { app.core.cancelWebDavRestore(token) } }
    }
}

@Composable
fun LoginRestoreSheet(model: BackupModel) {
    val sheet = LocalSheet.current
    val restore = remember { LoginRestore(model) }
    val job = restore.job
    HoldSheet(job.isRunning)
    DisposableEffect(restore) { onDispose { restore.leave() } }
    val result = restore.result
    if (result != null) {
        return FittedSheet({ SheetHeader(str(R.string.restore_results)) }, { SheetFooter { WideButton(str(R.string.done)) { sheet?.close() } } }) { Outcomes(result) }
    }
    val found = restore.found
    if (found != null) {
        val ready = found.rows.count { it.outcome == WebDavCredentialOutcome.Ready }
        val title = if (job.isRunning) str(R.string.checking_sign_ins_one_by_one) else plural(R.plurals.restore_and_sign_in_to_mailboxes, ready, ready)
        return FittedSheet({ SheetHeader(str(R.string.restore_mailbox_sign_ins)) }, {
            SheetFooter { WideButton(title, isEnabled = ready > 0, isBusy = job.isRunning, onClick = restore::restore) }
        }) {
            Outcomes(found.rows, str(R.string.backed_up, DateText.full(found.updatedAt)))
            SheetIssue(job)
        }
    }
    val focus = rememberEntryFocus()
    fun look() {
        if (restore.look()) focus.goTo(EntryField.Secret)
    }
    LaunchedEffect(Unit) { focus.goTo(EntryField.Secret) }
    FittedSheet({ SheetHeader(str(R.string.restore_mailbox_sign_ins)) }, {
        SheetFooter { WideButton(if (job.isRunning) str(R.string.decrypting) else str(R.string.show_mailboxes_in_backup), isBusy = job.isRunning, onClick = ::look) }
    }) {
        RecoveryKeyFields(restore.key, focus, str(R.string.the_key_created_when_mailbox_sign), ::look)
        SheetIssue(job)
    }
}

@Composable
private fun Outcomes(rows: List<WebDavCredentialRow>, footer: String? = null) {
    if (rows.isEmpty()) return BlankState(str(R.string.no_mailboxes_to_restore_in_this), isSmall = true)
    CellGroup(footer = footer, bottom = 12.dp) { for (row in rows) Cell(row.email, str(row.outcome.words), icon = { CellIcon(row.outcome.icon, row.outcome.color) }) }
}

@get:StringRes
private val WebDavCredentialOutcome.words: Int
    get() = when (this) {
        WebDavCredentialOutcome.Ready -> R.string.ready_to_restore
        WebDavCredentialOutcome.Restored -> R.string.signed_in
        WebDavCredentialOutcome.AlreadyConnected -> R.string.already_signed_in_keeps_the_password
        WebDavCredentialOutcome.MissingAccount -> R.string.sync_mailbox_settings_first_then_restore
        WebDavCredentialOutcome.ServerChanged -> R.string.servers_differ_from_the_backup_sign
        WebDavCredentialOutcome.LoginFailed -> R.string.the_password_may_have_changed_sign
        WebDavCredentialOutcome.Unavailable -> R.string.not_restored_yet_try_again_later
    }

@get:DrawableRes
private val WebDavCredentialOutcome.icon: Int
    get() = when (this) {
        WebDavCredentialOutcome.Ready -> R.drawable.ic_circle
        WebDavCredentialOutcome.Restored, WebDavCredentialOutcome.AlreadyConnected -> R.drawable.ic_check_circle_fill
        else -> R.drawable.ic_error
    }

private val WebDavCredentialOutcome.color: Color
    @Composable get() = when (this) {
        WebDavCredentialOutcome.Ready -> colors.brand
        WebDavCredentialOutcome.Restored, WebDavCredentialOutcome.AlreadyConnected -> colors.positive
        else -> colors.amber
    }
