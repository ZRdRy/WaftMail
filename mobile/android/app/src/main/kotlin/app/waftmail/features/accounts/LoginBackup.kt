package app.waftmail.features.accounts

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.AuthMethod
import app.waftmail.core.CoreText
import app.waftmail.core.ProviderKind
import app.waftmail.core.WebDavCredentialBackup
import app.waftmail.core.WebDavCredentialOperation
import app.waftmail.stores.Question
import app.waftmail.stores.app
import app.waftmail.system.Clipboard
import app.waftmail.ui.BlankState
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellIcon
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.Haptic
import app.waftmail.ui.HoldSheet
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Medium
import app.waftmail.ui.ProviderIcon
import app.waftmail.ui.Selectable
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.plural
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.launch

/** The sheets about the sealed copy of the mailboxes' passwords. */
enum class LoginStep {
    /** Which mailboxes are in it. */
    Choose,
    Restore,

    /** Going on with something that needs the recovery key after all. */
    Retry, Withdraw,
}

@Composable
fun LoginBackupSheet(step: LoginStep, model: BackupModel) = when (step) {
    LoginStep.Choose -> LoginChoiceSheet(model)
    LoginStep.Restore -> LoginRestoreSheet(model)
    LoginStep.Retry -> RecoveryKeySheet(str(R.string.retry_backup), str(R.string.continue_backup), model) { app.core.retryWebDavPasswords(it) }
    LoginStep.Withdraw -> RecoveryKeySheet(str(R.string.withdraw_backup), str(R.string.resume_withdrawal), model) { app.core.disableWebDavPasswords(it) }
}

/** The part of the page about the logins: whether they are backed up, and getting them back. */
@Composable
fun LoginBackupGroup(model: BackupModel) {
    val job = model.loginJob
    val state = model.passwords
    val operation = state?.operation
    val isBackedUp = state?.enabled == true
    // The question about stopping, while it is on the screen.
    var stopping by remember { mutableStateOf<Question?>(null) }
    val isStopping = stopping != null && app.toasts.question === stopping

    fun open(step: LoginStep) {
        job.issue = null
        model.loginStep = step
    }

    fun askToWithdraw() {
        job.issue = null
        stopping = Question(
            text(R.string.turn_off_sign_in_backup), text(R.string.this_deletes_the_sign_in_backup), text(R.string.turn_off), isDestructive = true,
        ) { model.finish(LoginStep.Withdraw) }.also(app.toasts::ask)
    }

    @Composable
    fun Action(title: String, run: () -> Unit) = Cell(title, color = colors.brandText, isEnabled = !job.isRunning, onClick = run)

    CellGroup(str(R.string.sign_in_credentials), str(R.string.the_recovery_key_is_shown_only)) {
        ToggleCell(
            str(R.string.back_up_mailbox_sign_ins_too),
            when {
                operation == WebDavCredentialOperation.Backup -> str(R.string.the_last_backup_isnt_confirmed_yet)
                operation == WebDavCredentialOperation.Withdraw -> str(R.string.the_backup_isnt_fully_removed_yet)
                isBackedUp -> plural(R.plurals.mailboxes_backed_up, state.selectedIds.size, state.selectedIds.size)
                else -> str(R.string.sign_in_to_the_chosen_mailboxes)
            },
            isOn = model.loginStep == LoginStep.Choose || isBackedUp && !isStopping && !job.isRunning,
            isEnabled = state != null && operation == null && !job.isRunning, detailColor = if (operation == null) colors.ink3 else colors.amber,
        ) { if (it) open(LoginStep.Choose) else askToWithdraw() }
        when (operation) {
            WebDavCredentialOperation.Backup -> {
                Action(str(R.string.retry_backup)) { model.finish(LoginStep.Retry) }
                Action(str(R.string.withdraw_backup), ::askToWithdraw)
            }
            WebDavCredentialOperation.Withdraw -> Action(str(R.string.resume_withdrawal)) { model.finish(LoginStep.Withdraw) }
            null -> {
                if (isBackedUp) Action(str(R.string.choose_mailboxes_to_back_up)) { open(LoginStep.Choose) }
                Action(str(R.string.restore_mailboxes_from_backup)) { open(LoginStep.Restore) }
            }
        }
    }
    if (state?.issue != null && job.issue == null) {
        Text(CoreText.localized(state.issue), Modifier.fillMaxWidth().padding(start = 32.dp, end = 32.dp, bottom = 22.dp), 13.sp, color = colors.amber)
    }
    Appearing(job.issue) { IssueCard(it, Modifier.padding(bottom = 22.dp)) }
}

/** Choosing the mailboxes whose logins are backed up, and keeping the key they are sealed with. */
@Stable
private class LoginChoice(private val backup: BackupModel, private val close: () -> Unit) {
    /** Only a password can be backed up; signing in on a web page has to be done on each device. */
    val accounts = app.accounts.filter { it.authMethod == AuthMethod.Password && it.provider != ProviderKind.Demo && !it.needsReauth }
    var chosen by mutableStateOf(backup.passwords?.selectedIds.orEmpty().ifEmpty { accounts.map { it.id } }.toSet())

    /** The drive has a backup already, sealed with a key this phone does not have. */
    var needsKey by mutableStateOf(false)
        private set
    val key = TextFieldState()

    /** What the mail code has prepared; nothing is on the drive before it is confirmed. */
    var offer by mutableStateOf<WebDavCredentialBackup?>(null)
        private set
    val job = SheetJob()
    private var isOpen = true

    /** Goes on with what is chosen. Returns whether the key is missing for that. */
    fun goOn(): Boolean {
        val token = offer?.token
        val typed = RecoveryKey.within(key.words)
        when {
            token != null -> job.run(backup::explain) { finish(token) }
            needsKey && typed.isEmpty() -> return true
            else -> job.run(backup::explain) { prepare(typed.takeIf { needsKey }) }
        }
        return false
    }

    private suspend fun prepare(typed: String?) {
        val offer = app.core.prepareWebDavPasswords(accounts.map { it.id }.filter(chosen::contains), typed)
        val token = offer.token
        when {
            token == null -> needsKey = true
            !isOpen -> cancel(token)
            else -> {
                key.words = ""
                this.offer = offer
                // Without anything to decide or to write down, it goes on.
                if (offer.recoveryKey == null && !offer.replacesOtherDevice) finish(token)
            }
        }
    }

    private suspend fun finish(token: String) {
        offer = offer?.copy(token = null)
        try {
            app.core.confirmWebDavPasswords(token)
            app.toasts.show(text(R.string.sign_ins_encrypted_and_backed_up), R.drawable.ic_cloud_upload)
        } catch (error: Exception) {
            // The page goes on from here: it knows whether the backup may have arrived after all.
            backup.loginJob.issue = backup.explain(error)
        }
        backup.load()
        close()
    }

    fun leave() {
        isOpen = false
        offer?.token?.let(::cancel)
    }

    private fun cancel(token: String) {
        app.scope.launch { runCatching { app.core.cancelWebDavRestore(token) } }
    }
}

@Composable
private fun LoginChoiceSheet(model: BackupModel) {
    val sheet = LocalSheet.current
    val choice = remember { LoginChoice(model) { sheet?.close() } }
    val job = choice.job
    HoldSheet(job.isRunning)
    DisposableEffect(choice) { onDispose { choice.leave() } }
    val key = choice.offer?.recoveryKey
    if (key != null) return KeepKey(key, choice)
    if (choice.accounts.isEmpty()) {
        return FittedSheet({ SheetHeader(str(R.string.back_up_mailbox_sign_ins)) }) {
            BlankState(str(R.string.no_mailboxes_to_back_up), str(R.string.only_mailboxes_that_use_a_password), isSmall = true)
        }
    }
    val focus = rememberEntryFocus()
    fun goOn() {
        if (choice.goOn()) focus.goTo(EntryField.Secret)
    }
    LaunchedEffect(choice.needsKey) { if (choice.needsKey) focus.goTo(EntryField.Secret) }
    FittedSheet({ SheetHeader(str(R.string.back_up_mailbox_sign_ins)) }, {
        SheetFooter {
            val title = if (job.isRunning) str(R.string.backing_up) else if (choice.offer == null) str(R.string.back_up) else str(R.string.back_up_from_this_device)
            WideButton(title, isEnabled = choice.accounts.any { it.id in choice.chosen }, isBusy = job.isRunning, onClick = ::goOn)
        }
    }) {
        CellGroup(footer = str(R.string.passwords_are_encrypted_on_this_device)) {
            for (account in choice.accounts) {
                val isChosen = account.id in choice.chosen
                Cell(app.name(account), account.email, Modifier.semantics { selected = isChosen }, icon = { ProviderIcon(account.provider, email = account.email) }, onClick = {
                    Haptic.tick()
                    choice.chosen = if (isChosen) choice.chosen - account.id else choice.chosen + account.id
                }) { ChoiceTick(isChosen) }
            }
        }
        if (choice.needsKey && choice.offer == null) RecoveryKeyFields(choice.key, focus, str(R.string.the_cloud_drive_already_has_a), ::goOn)
        if (choice.offer?.replacesOtherDevice == true) {
            Text(
                str(R.string.another_device_has_been_updating_this), Modifier.fillMaxWidth().padding(start = 32.dp, end = 32.dp, bottom = 14.dp), 14.sp, color = colors.ink2,
            )
        }
        SheetIssue(job)
    }
}

/** Shows the new recovery key, this once, and goes on when it has been put somewhere safe. */
@Composable
private fun KeepKey(key: String, choice: LoginChoice) {
    var isSaved by remember { mutableStateOf(false) }
    val job = choice.job
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/plain")) { file ->
        if (file != null) app.scope.launch {
            runCatching { RecoveryKey.write(key, file) }.onSuccess { app.toasts.show(text(R.string.saved_as_a_file)) }.onFailure { app.toasts.show(text(R.string.couldnt_save_the_file_try_again), R.drawable.ic_error) }
        }
    }
    val fileName = str(R.string.waft_recovery_key)
    FittedSheet({ SheetHeader(str(R.string.save_your_recovery_key)) }, {
        SheetFooter {
            WideButton(if (job.isRunning) str(R.string.backing_up) else str(R.string.back_up_mailbox_sign_ins), isEnabled = isSaved, isBusy = job.isRunning) { choice.goOn() }
        }
    }) {
        SheetIntro(str(R.string.youll_need_it_to_restore_sign))
        CellGroup {
            Selectable { Text(key, Modifier.fillMaxWidth().padding(16.dp), weight = Medium, isMono = true, lineSpacing = 4f) }
            Cell(str(R.string.copy_2), color = colors.brandText, icon = { CellIcon(R.drawable.ic_content_copy) }, onClick = {
                Clipboard.putKey(key, 300_000)
                Haptic.success()
                app.toasts.show(text(R.string.copied_clears_in_5_minutes), R.drawable.ic_content_copy)
            })
            Cell(str(R.string.save_as_file), color = colors.brandText, icon = { CellIcon(R.drawable.ic_file_save) }, onClick = { save.launch("$fileName.txt") })
        }
        CellGroup(bottom = 12.dp) { ToggleCell(str(R.string.ive_saved_my_recovery_key), isOn = isSaved) { isSaved = it } }
        SheetIssue(job)
    }
}
