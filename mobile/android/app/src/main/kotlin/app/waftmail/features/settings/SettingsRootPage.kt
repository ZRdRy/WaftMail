package app.waftmail.features.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.BuildConfig
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.AuthMethod
import app.waftmail.features.settings.services.AiService
import app.waftmail.features.settings.services.ServiceSetup
import app.waftmail.features.settings.services.TranslationEngine
import app.waftmail.stores.AddMailboxStart
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.system.DeviceLock
import app.waftmail.system.NotificationAccess
import app.waftmail.ui.BarTitle
import app.waftmail.ui.Bold
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellIcon
import app.waftmail.ui.LocalPage
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.OnReturn
import app.waftmail.ui.PageBar
import app.waftmail.ui.ProviderIcon
import app.waftmail.ui.Text
import app.waftmail.ui.TileIcon
import app.waftmail.ui.colors
import app.waftmail.ui.plural
import app.waftmail.ui.str
import app.waftmail.ui.underBars
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

/** The first page of the settings: the mailboxes, then every other page with what is chosen on it. */
@Composable
fun SettingsRootPage() {
    val here = Route.Settings(SettingsPage.Root)
    val summary = app.router.memory(here) { SettingsSummary() }
    val room = LocalRoom.current
    val scroll = rememberScrollState()
    val density = LocalDensity.current
    val hasTitle by remember(density) { derivedStateOf { scroll.value > with(density) { 40.dp.toPx() } } }
    // Also while one of the pages stands beside it.
    if (LocalPage.current == here && app.router.isInView(here)) OnReturn(app.router.opened, ServiceSetup.kept) { summary.load() }
    Box(Modifier.fillMaxSize().background(colors.group)) {
        Column(Modifier.underBars().fillMaxSize().verticalScroll(scroll).padding(room.left, room.barBottom, room.right, room.rise + 10.dp)) {
            if (room.isShort) {
                Box(Modifier.padding(top = 14.dp))
            } else {
                Text(
                    str(R.string.settings), Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 2.dp, bottom = 14.dp).semantics { heading() }, 34.sp, Bold,
                    tracking = (-0.2).sp, lines = 1, autoSize = TextAutoSize.StepBased(20.sp, 34.sp, 1.sp),
                )
            }
            CellGroup {
                for (account in app.accounts) key(account.id) {
                    PageCell(app.name(account), Route.Account(account.id), detail = account.email, problem = problem(account), icon = { ProviderIcon(account.provider, email = account.email) })
                }
                if (app.accounts.size > 1) PageCell(str(R.string.mailbox_order), SettingsPage.AccountOrder) { CellIcon(R.drawable.ic_swap_vert) }
                Cell(str(R.string.add_account_2), color = colors.brandText, icon = { CellIcon(R.drawable.ic_add) }, onClick = { app.router.present(SheetRoute.AddMailbox(AddMailboxStart.Providers)) })
            }
            Pages(summary)
        }
        PageBar({ BarTitle(str(R.string.settings), isShown = hasTitle || room.isShort) }, ground = colors.group, scrolled = { scroll.value.toFloat() })
    }
}

@Composable
private fun Pages(summary: SettingsSummary) {
    val off = str(R.string.off)
    CellGroup {
        PageCell(str(R.string.general), SettingsPage.General, icon = { TileIcon(R.drawable.ic_tune, TileColor.Grey) })
        val notifies = summary.mayNotify && app.settings.newMailNotifications
        PageCell(str(R.string.notifications), SettingsPage.Notifications, if (notifies) str(R.string.on) else off) { TileIcon(R.drawable.ic_notifications, TileColor.Red) }
        PageCell(str(R.string.swipe_actions), SettingsPage.Swipes) { TileIcon(R.drawable.ic_swipe, TileColor.Blue) }
        PageCell(str(R.string.app_lock), SettingsPage.Lock, if (app.prefs.lock) str(summary.owner.title) else off) { TileIcon(R.drawable.ic_fingerprint, TileColor.Green) }
    }
    CellGroup {
        PageCell(str(R.string.reading), SettingsPage.Reading) { TileIcon(R.drawable.ic_menu_book, TileColor.Amber) }
        PageCell(str(R.string.compose_signatures), SettingsPage.Writing) { TileIcon(R.drawable.ic_edit_note, TileColor.Blue) }
        PageCell(str(R.string.word_translation), SettingsPage.Translation, summary.engine?.let { str(it) }) { TileIcon(R.drawable.ic_translate, TileColor.Teal) }
        PageCell(str(R.string.ai_security), SettingsPage.Ai, summary.ai?.let { str(it) }) { TileIcon(R.drawable.ic_auto_awesome, TileColor.Violet) }
    }
    CellGroup {
        PageCell(str(R.string.contacts), SettingsPage.Contacts, summary.contacts?.let { plural(R.plurals.people_count, it, it) }) { TileIcon(R.drawable.ic_contacts, TileColor.Grey) }
        PageCell(str(R.string.backup_sync), SettingsPage.Backup, summary.isSynced?.let { if (it) "WebDAV" else off }) { TileIcon(R.drawable.ic_cloud_upload, TileColor.Sky) }
    }
    CellGroup { PageCell(str(R.string.about_waft), SettingsPage.About, BuildConfig.VERSION_NAME) { TileIcon(R.drawable.ic_info, TileColor.Grey) } }
}

/** What the user has to see to before the mailbox works again. */
@Composable
private fun problem(account: Account): String? {
    val status = app.syncStatuses[account.id]
    return when {
        app.isLockedOut(account) -> if (account.authMethod == AuthMethod.Oauth) str(R.string.sign_in_again_needed) else str(R.string.password_update_needed_2)
        status?.needsReview == true -> str(R.string.has_actions_to_review)
        status?.state == "error" -> str(R.string.couldnt_check_mail)
        else -> null
    }
}

/** What the first page says about the pages behind it. */
@Stable
private class SettingsSummary {
    /** The system lets the app notify. */
    var mayNotify by mutableStateOf(NotificationAccess.current == NotificationAccess.Allowed)
        private set
    var owner by mutableStateOf(DeviceLock.kind)
        private set
    var engine by mutableStateOf<Int?>(null)
        private set
    var ai by mutableStateOf<Int?>(null)
        private set
    var contacts by mutableStateOf<Int?>(null)
        private set
    var isSynced by mutableStateOf<Boolean?>(null)
        private set

    suspend fun load() = coroutineScope {
        mayNotify = NotificationAccess.current == NotificationAccess.Allowed
        owner = DeviceLock.kind
        launch { runCatching { app.core.translationConfig() }.onSuccess { engine = TranslationEngine.of(it.provider).title } }
        launch { runCatching { app.core.aiConfig() }.onSuccess { ai = if (!it.enabled) R.string.off_2 else if (it.hasApiKey) AiService.of(it.providerPreset).name else R.string.key_missing } }
        launch { runCatching { ContactBook.count() }.onSuccess { contacts = it } }
        launch { runCatching { app.core.webDavStatus() }.onSuccess { isSynced = it.url != null } }
        Unit
    }
}
