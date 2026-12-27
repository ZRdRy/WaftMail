package app.waftmail.system

import android.Manifest
import android.app.NotificationManager
import android.os.Build
import app.waftmail.stores.app

/** What the system lets the app do about notifications. */
enum class NotificationAccess {
    /** The system would ask the user. */
    Askable, Denied, Allowed;

    companion object {
        /** What a picture of the settings pretends the user answered. */
        var pretended: NotificationAccess? = null

        val current: NotificationAccess
            get() {
                pretended?.let { return it }
                return when {
                    app.context.getSystemService(NotificationManager::class.java).areNotificationsEnabled() -> Allowed
                    Build.VERSION.SDK_INT < 33 -> Denied
                    app.prefs.declinedToNotify && !wasDeclined -> Denied
                    else -> Askable
                }
            }

        /** The system says so after a first no, and not any more after the second. */
        private val wasDeclined: Boolean
            get() = Build.VERSION.SDK_INT >= 33 && app.activity?.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS) == true

        /** Asks the user, if the system still does that. Whoever leaves without an answer can be asked again. */
        suspend fun ask(): NotificationAccess {
            if (Build.VERSION.SDK_INT < 33 || current != Askable || app.activity == null) return current
            app.prefs.askedToNotify = true
            val before = wasDeclined
            val isAllowed = Permission.ask(Manifest.permission.POST_NOTIFICATIONS)
            app.prefs.declinedToNotify = !isAllowed && before && !wasDeclined
            return current
        }
    }
}
