package app.waftmail.features.system

import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.ServiceCompat
import app.waftmail.stores.app
import kotlinx.coroutines.launch

/**
 * Keeps the app alive while mail is on its way. Swiped away from among the recent apps, it would end at
 * once, and nobody could tell whether the mail went out. Android 12 and later only show that when it takes
 * more than ten seconds.
 */
class Sending : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        try {
            ServiceCompat.startForeground(this, 1, MailNotices.sending(), if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE else 0)
        } catch (_: IllegalStateException) {
            // The app is off the screen for too long already.
        }
        app.scope.launch {
            app.sendsOut()
            stopSelf(startId)
        }
        return START_NOT_STICKY
    }

    /** It may take three minutes. What is left then is the job's to do. */
    override fun onTimeout(startId: Int) = stopSelf()

    companion object {
        fun start() {
            try {
                app.context.startService(Intent(app.context, Sending::class.java))
            } catch (_: IllegalStateException) {
                // Only an app that was just seen may do this. The job sends the mail.
            }
        }
    }
}
