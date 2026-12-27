package app.waftmail.system

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import app.waftmail.R
import app.waftmail.stores.app
import app.waftmail.ui.text

/** The pages of the system's settings the app leads to. */
object SystemSettings {
    /** What the app may notify about. */
    fun notifications() = open(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, app.context.packageName))

    /** Everything about this app: its battery use is one step from there. */
    fun ofApp() = open(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", app.context.packageName, null)))

    fun open(intent: Intent) {
        try {
            app.context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (_: ActivityNotFoundException) {
            app.toasts.show(text(R.string.open_this_page_in_the_system), R.drawable.ic_error)
        }
    }
}
