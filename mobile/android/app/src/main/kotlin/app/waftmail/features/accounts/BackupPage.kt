package app.waftmail.features.accounts

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.CoreText
import app.waftmail.features.accounts.BackupModel.Work
import app.waftmail.stores.Question
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.CellValue
import app.waftmail.ui.DateText
import app.waftmail.ui.Icon
import app.waftmail.ui.Mark
import app.waftmail.ui.ProviderIcon
import app.waftmail.ui.Segments
import app.waftmail.ui.Semibold
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.Unfolding
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.plural
import app.waftmail.ui.str
import app.waftmail.ui.text

/** Settings › Backup: the mailboxes' set-up, and if wanted their logins, on the user's own drive. */
@Composable
fun BackupPage() {
    val model = remember { app.router.memory(Route.Settings(SettingsPage.Backup)) { BackupModel() } }
    SharedLabels { CellPage(str(R.string.backup_sync)) { BackupContent(model) } }
}

/**
 * Connecting to the drive and everything after that. While there is no mailbox yet, it gets back those of
 * another device.
 */
@Composable
fun BackupContent(model: BackupModel, isRestoring: Boolean = false) {
    // The switch is on, but no drive is connected yet.
    var wantsSync by remember { mutableStateOf(false) }
    // The question about stopping, while it is on the screen.
    var stopping by remember { mutableStateOf<Question?>(null) }
    LaunchedEffect(DriveWatch.changes) { model.load() }
    LaunchedEffect(Unit) { AccountScenes.arrange(model)?.let { wantsSync = it } }
    LaunchedEffect(model.isConnected) { if (model.isConnected) wantsSync = false }

    val isConnected = model.isConnected
    val isStopping = stopping != null && app.toasts.question === stopping || model.work == Work.Disconnecting
    val isOn = if (isConnected) !isStopping else wantsSync
    if (!isRestoring) {
        CellGroup(footer = str(R.string.keeps_your_mailbox_settings_encrypted_on)) {
            ToggleCell(str(R.string.sync_with_webdav), isOn = isOn, isEnabled = model.status != null) { on ->
                model.job.issue = null
                if (!isConnected) {
                    wantsSync = on
                } else if (!on) {
                    stopping = Question(text(R.string.stop_syncing), text(R.string.the_mailboxes_on_this_device_and), text(R.string.stop_syncing_2), isDestructive = true, run = model::disconnect)
                        .also(app.toasts::ask)
                }
            }
        }
    }
    Unfolding(!isConnected && (isRestoring || isOn)) {
        Column {
            if (isRestoring) {
                Text(
                    str(R.string.connect_the_cloud_drive_your_other), Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, bottom = 20.dp),
                    15.sp, color = colors.ink2, lineSpacing = 3f, isBalanced = true,
                )
            }
            DriveForm(model, isRestoring)
        }
    }
    Unfolding(isConnected) { if (isRestoring) RestoredMailboxes(model) else ConnectedDrive(model) }

    // A drive at home can answer before the question about its certificate has left, so they take turns.
    val certificate = model.certificate
    val plan = model.plan
    val step = model.loginStep
    when {
        certificate != null -> PageSheet("certificate ${certificate.fingerprint}", { model.certificate = null }) {
            CertificateSheet(certificate) { model.trust(certificate, isRestoring) }
        }
        plan != null -> PageSheet("plan ${plan.preview.token}", { model.plan = null }) { SyncPlanSheet(model, plan) }
        step != null -> PageSheet("logins $step", { model.loginStep = null }) { LoginBackupSheet(step, model) }
    }
}

/** What connecting to a drive asks for. */
@Composable
private fun DriveForm(model: BackupModel, isRestoring: Boolean) {
    val entry = model.entry
    val drive = entry.form.drive
    val focus = rememberEntryFocus()
    val clipboard = remember { ClipboardWatch() }
    fun connect() = focus.goTo(model.connect(isRestoring))
    val advice = if (isRestoring) {
        str(R.string.enter_the_same_details_as_on)
    } else {
        str(R.string.the_sync_passphrase_is_up_to, str(drive.preparation))
    }
    Column {
        CellGroup(str(R.string.cloud_drive), advice, bottom = if (drive.guide == null) 22.dp else 0.dp) {
            Box(Modifier.heightIn(min = 52.dp).padding(horizontal = 16.dp), Alignment.Center) {
                Segments(WebDavDrive.entries.map { str(it.title) }, drive.ordinal) { entry.form = entry.form.on(WebDavDrive.entries[it]) }
            }
            EntryTextCell(str(R.string.address), entry.folder, drive.folderPrompt, EntryField.Folder, focus, EntryKind.Host) { focus.goTo(EntryField.User) }
            EntryTextCell(str(R.string.username), entry.user, str(drive.userPrompt), EntryField.User, focus, EntryKind.User) { focus.goTo(EntryField.WebPassword) }
            SecretCell(str(drive.passwordLabel), entry.password, str(drive.passwordLabel), EntryField.WebPassword, focus, clipboard, action = ImeAction.Next) {
                focus.goTo(EntryField.Passphrase)
            }
            SecretCell(
                str(R.string.sync_passphrase), entry.passphrase, str(R.string.at_least_12_characters), EntryField.Passphrase, focus, isKnown = false, action = ImeAction.Go, onAction = ::connect,
            )
        }
        if (drive.guide != null) {
            LinkButton(str(R.string.setup_guide), Modifier.padding(start = 22.dp, bottom = 10.dp), 13.sp) {
                focus.goTo(null)
                WebTab.open(drive.guide)
            }
        }
        Appearing(model.job.issue) { IssueCard(it, Modifier.padding(bottom = 22.dp)) }
        val isBusy = model.work == Work.Connecting
        WideButton(
            if (isBusy) str(R.string.connecting) else str(R.string.connect_and_preview), Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, bottom = 22.dp),
            isEnabled = model.work == null || isBusy, isBusy = isBusy, onClick = ::connect,
        )
    }
}

@Composable
private fun ConnectedDrive(model: BackupModel) {
    // What was known last still stands here while it glides away.
    val status = rememberLast(model.status?.takeIf { it.url != null }) ?: return
    Column {
        CellGroup(str(R.string.cloud_drive)) {
            Cell(str(R.string.address)) {
                // Without what every address starts with.
                val place = status.url.orEmpty().removePrefix("https://").trim('/')
                Text(place, Modifier.widthIn(max = 240.dp), 16.sp, color = colors.ink3, lines = 1, overflow = TextOverflow.MiddleEllipsis)
            }
        }
        CellGroup(str(R.string.status)) {
            Cell(plural(R.plurals.mailboxes_2, status.accountCount, status.accountCount)) {
                val last = status.lastSyncedAt
                CellValue(
                    when {
                        last == null -> str(R.string.not_synced_yet)
                        System.currentTimeMillis() - last < 60_000 -> str(R.string.synced_just_now)
                        else -> str(R.string.synced, DateText.full(last))
                    },
                    Mark.None, 240.dp,
                )
            }
            if (status.issue != null) Text(CoreText.localized(status.issue), Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp), 15.sp, color = colors.amber)
            val isSyncing = model.work == Work.Syncing
            Cell(if (isSyncing) str(R.string.syncing) else str(R.string.sync_now), color = colors.brandText, isEnabled = model.work == null, onClick = model::syncNow) {
                if (isSyncing) Spinner(20.dp, colors.ink3)
            }
        }
        Appearing(model.job.issue) { IssueCard(it, Modifier.padding(bottom = 22.dp)) }
        LoginBackupGroup(model)
    }
}

/** The mailboxes that came back, and what they still need. */
@Composable
private fun RestoredMailboxes(model: BackupModel) {
    val waiting = model.waiting
    Column {
        Column(
            Modifier.fillMaxWidth().padding(start = 30.dp, end = 30.dp, bottom = 26.dp), Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally,
        ) {
            Box(Modifier.padding(bottom = 14.dp).size(74.dp).background(colors.positive, CircleShape), Alignment.Center) { Icon(R.drawable.ic_check_bold, size = 42.dp, tint = Color.White) }
            Text(plural(R.plurals.mailboxes_restored, app.accounts.size, app.accounts.size), Modifier.semantics { heading() }, 24.sp, Semibold, align = TextAlign.Center)
            Text(
                if (waiting.isEmpty()) str(R.string.all_signed_in_and_receiving_mail) else str(R.string.the_settings_dont_include_passwords_use),
                size = 15.5.sp, color = colors.ink2, align = TextAlign.Center, lineSpacing = 3f, isBalanced = true,
            )
        }
        CellGroup {
            for (account in app.accounts) {
                val isWaiting = account in waiting
                Cell(
                    app.name(account), account.email, icon = { ProviderIcon(account.provider, email = account.email) },
                    onClick = if (isWaiting) ({ app.router.present(SheetRoute.FixAccount(account.id)) }) else null,
                ) { if (isWaiting) CellValue(str(R.string.sign_in_needed)) else CellValue(mark = Mark.Tick) }
            }
        }
        Column(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
            if (waiting.isNotEmpty()) WideButton(str(R.string.sign_in_with_recovery_key)) { model.loginStep = LoginStep.Restore }
            GoToInbox(if (waiting.isEmpty()) ButtonKind.Prominent else ButtonKind.Plain)
        }
    }
}
