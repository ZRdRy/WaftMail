package app.waftmail.features.settings

import android.app.admin.DevicePolicyManager
import android.content.Intent
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.stores.app
import app.waftmail.system.DeviceLock
import app.waftmail.system.SystemSettings
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.OnReturn
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.Unfolding
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.launch

/** Whether Waft asks who is holding the phone, and after how long away. */
@Composable
fun LockSettings() {
    val prefs = app.prefs
    var kind by remember { mutableStateOf(DeviceLock.kind) }
    // It moves under the finger, and back if the owner does not confirm.
    var wanted by remember { mutableStateOf<Boolean?>(null) }
    OnReturn { kind = DeviceLock.kind }

    // Asked in both directions: whoever borrows the phone should not be able to turn it off.
    fun turn(on: Boolean) {
        wanted = on
        app.scope.launch {
            if (DeviceLock.ask(if (on) text(R.string.confirm_its_you_to_turn_on) else text(R.string.confirm_its_you_to_turn_off))) prefs.lock = on
            wanted = null
        }
    }

    CellPage(str(R.string.app_lock)) {
        CellGroup(footer = str(kind.explanation)) {
            val isOn = wanted ?: prefs.lock
            ToggleCell(str(kind.lockTitle), isOn = isOn, isEnabled = kind != DeviceLock.Kind.None || isOn, onChange = ::turn)
            Unfolding(kind == DeviceLock.Kind.None) { ActionCell(str(R.string.set_a_screen_lock), onClick = { SystemSettings.open(Intent(DevicePolicyManager.ACTION_SET_NEW_PASSWORD)) }) }
            Unfolding(prefs.lock) {
                val times = listOf(0 to str(R.string.immediately), 1 to str(R.string.after_1_minute), 5 to str(R.string.after_5_minutes), 15 to str(R.string.after_15_minutes))
                ChoiceCell(str(R.string.lock_automatically), times, prefs.autoLockMinutes) { prefs.autoLockMinutes = it }
            }
        }
        Unfolding(prefs.lock) {
            val notes = listOfNotNull(
                str(R.string.while_waft_is_locked_notifications_still).takeIf { app.settings.showNotificationDetails },
                str(R.string.on_this_version_of_android_waft).takeIf { !DeviceLock.leavesScreenshots },
            )
            CellGroup(footer = notes.joinToString("\n").ifEmpty { null }) { ActionCell(str(R.string.lock_now), onClick = app::lockNow) }
        }
    }
}

@get:StringRes
val DeviceLock.Kind.title: Int
    get() = when (this) {
        DeviceLock.Kind.Fingerprint -> R.string.word_fingerprint
        DeviceLock.Kind.Face -> R.string.face
        DeviceLock.Kind.Either -> R.string.fingerprint_or_face
        DeviceLock.Kind.ScreenLock, DeviceLock.Kind.None -> R.string.screen_lock
    }

@get:StringRes
private val DeviceLock.Kind.lockTitle: Int
    get() = when (this) {
        DeviceLock.Kind.Fingerprint -> R.string.lock_waft_with_fingerprint
        DeviceLock.Kind.Face -> R.string.lock_waft_with_your_face
        DeviceLock.Kind.Either -> R.string.lock_waft_with_fingerprint_or_face
        DeviceLock.Kind.ScreenLock, DeviceLock.Kind.None -> R.string.lock_waft_with_the_screen_lock
    }

@get:StringRes
private val DeviceLock.Kind.explanation: Int
    get() = when (this) {
        DeviceLock.Kind.Fingerprint -> R.string.waft_asks_for_your_fingerprint_when
        DeviceLock.Kind.Face -> R.string.waft_checks_your_face_when_it
        DeviceLock.Kind.Either -> R.string.waft_asks_for_your_fingerprint_or
        DeviceLock.Kind.ScreenLock -> R.string.waft_asks_for_the_screen_lock
        DeviceLock.Kind.None -> R.string.set_a_screen_lock_for_this
    }
