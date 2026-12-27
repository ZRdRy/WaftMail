package app.waftmail

import android.app.Application
import android.content.ComponentCallbacks2
import android.content.res.Configuration
import android.text.format.DateFormat
import app.waftmail.core.CoreText
import app.waftmail.core.Vault
import app.waftmail.mail.MailBody
import app.waftmail.mail.MailWebView
import app.waftmail.mail.PhotoStore
import app.waftmail.mail.RemotePictures
import app.waftmail.stores.AppModel
import app.waftmail.stores.app
import app.waftmail.ui.DateText
import app.waftmail.ui.Words
import kotlinx.coroutines.launch

class WaftApp : Application() {
    override fun onCreate() {
        super.onCreate()
        app.context = this
        Words.from = { resources }
        DateText.hasLongDay = { DateFormat.is24HourFormat(this) }
        Vault.open(this)
        CoreText.prepare(this)
    }

    /** What is quickly made again is not kept while nobody looks, or once memory is short. */
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        @Suppress("DEPRECATION")
        if (level < ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL) return
        PhotoStore.forget()
        if (app.phase == AppModel.Phase.Ready) app.scope.launch { runCatching { app.core.trimMemory() } }
        // Only out of sight for now, it keeps what it opens letters with.
        if (level == ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN) return
        MailWebView.dropSpares()
        MailBody.forget()
        RemotePictures.forget()
    }

    override fun onConfigurationChanged(configuration: Configuration) {
        super.onConfigurationChanged(configuration)
        app.followLanguage()
    }
}
