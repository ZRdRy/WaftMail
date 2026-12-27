package app.waftmail.features.settings

import android.app.ActivityManager
import android.os.PowerManager
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.stores.Prefs
import app.waftmail.stores.app
import app.waftmail.system.IconBadge
import app.waftmail.system.NotificationAccess
import app.waftmail.system.SystemSettings
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.CellValue
import app.waftmail.ui.LinedColumn
import app.waftmail.ui.OnReturn
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.Unfolding
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.launch

/** Which mail the phone tells about, and what it says. */
@Composable
fun NotificationSettings() {
    val scope = rememberCoroutineScope()
    var access by remember { mutableStateOf(NotificationAccess.current) }
    var battery by remember { mutableStateOf(batteryUse()) }
    // It goes on under the finger, and off again if the system says no.
    var isAsking by remember { mutableStateOf(false) }
    val notifies = app.settings.newMailNotifications && access == NotificationAccess.Allowed
    OnReturn {
        if (!isAsking) access = NotificationAccess.current
        battery = batteryUse()
    }

    fun turn(on: Boolean) {
        app.updateSettings { it.copy(newMailNotifications = on) }
        if (!on) return
        isAsking = true
        scope.launch {
            access = NotificationAccess.ask()
            isAsking = false
        }
    }

    CellPage(str(R.string.notifications), beside = {
        CodeGroup()
        Unfolding(notifies) { MailboxGroup() }
        CellGroup(str(R.string.checking_mail_in_the_background), str(R.string.waft_has_no_servers_of_its)) {
            Cell(str(R.string.app_battery_usage), onClick = SystemSettings::ofApp) { CellValue(battery) }
        }
    }) {
        CellGroup {
            val isDenied = access == NotificationAccess.Denied
            ToggleCell(str(R.string.new_mail_notifications), if (isDenied) str(R.string.notifications_for_waft_are_off_in) else null, notifies || isAsking, onChange = ::turn)
            Unfolding(isDenied) { ActionCell(str(R.string.allow_in_settings), onClick = SystemSettings::notifications) }
            Unfolding(notifies) {
                LinedColumn {
                    ToggleCell(str(R.string.show_message_content), str(R.string.when_off_it_only_says_new), app.settings.showNotificationDetails) { on ->
                        app.updateSettings { it.copy(showNotificationDetails = on) }
                    }
                    if (IconBadge.isSupported) ToggleCell(str(R.string.unread_count_on_app_icon), isOn = app.prefs.badge) { app.prefs.badge = it }
                }
            }
        }
    }
}

@Composable
private fun CodeGroup() = CellGroup(str(R.string.verification_code), str(R.string.when_a_code_arrives_it_drops)) {
    ToggleCell(str(R.string.show_sign_in_codes_at_the), isOn = app.settings.signInNotch) { on -> app.updateSettings { it.copy(signInNotch = on) } }
}

@Composable
private fun MailboxGroup() = CellGroup(str(R.string.notify_me_about)) {
    val choices = listOf(
        Prefs.NotifyScope.All to str(R.string.all_mail), Prefs.NotifyScope.Important to str(R.string.conversations_codes), Prefs.NotifyScope.None to str(R.string.none_3),
    )
    for (account in app.accounts) {
        ChoiceCell(app.name(account), choices, app.prefs.notifyScopes[account.id] ?: Prefs.NotifyScope.All) { app.prefs.notifyScopes += account.id to it }
    }
}

/** What the system lets the app do while it is not on the screen, in the words of the system. */
private fun batteryUse(): String = when {
    app.context.getSystemService(ActivityManager::class.java).isBackgroundRestricted -> text(R.string.restricted)
    app.context.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(app.context.packageName) -> text(R.string.unrestricted)
    else -> text(R.string.optimized)
}
