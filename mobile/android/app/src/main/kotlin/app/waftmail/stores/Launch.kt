package app.waftmail.stores

import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import androidx.core.content.edit
import app.waftmail.BuildConfig
import app.waftmail.core.CoreOptions
import app.waftmail.core.CoreText
import java.io.File

/**
 * How the app was launched. Debug builds can open a fictional mailbox, go straight to one state of a
 * page and pick the appearance, for tests and screenshots without anyone's mail:
 *
 *     adb shell am start -n app.waftmail.android.debug/app.waftmail.MainActivity -d waft-demo://inbox?theme=dark
 */
object Launch {
    var isDemo = false
        private set
    var scene: String? = null
        private set
    var theme: String? = null
        private set
    private var isShown = true

    /** Reads what the app was started with; whether that is a state to show. One process has one mailbox: the first link decides. */
    fun read(intent: Intent?): Boolean {
        val link = intent?.data ?: return false
        if (!BuildConfig.HAS_DEMO || link.scheme != "waft-demo") return false
        isDemo = true
        scene = link.host
        theme = link.getQueryParameter("theme")
        isShown = false
        return true
    }

    /** The state to open, once: another window of the app goes on with what is open. */
    fun takeScene(): String? = scene.takeIf { !isShown }.also { isShown = true }

    /** The demo keeps its choices apart, and starts afresh every time. */
    fun prefs(context: Context): SharedPreferences {
        if (!isDemo) return context.getSharedPreferences("waft", Context.MODE_PRIVATE)
        return context.getSharedPreferences("demo", Context.MODE_PRIVATE).also { it.edit { clear() } }
    }

    fun coreOptions(context: Context): CoreOptions {
        val place = if (isDemo) File(context.cacheDir, "Demo") else File(context.filesDir, "Waft")
        if (isDemo) place.deleteRecursively()
        val files = File(place, "Files")
        files.mkdirs()
        return CoreOptions(
            dataDir = place.path,
            filesDir = files.path,
            language = CoreText.language(context),
            demo = isDemo,
            keychainService = if (isDemo) null else "app.waftmail.android",
            backgroundSync = !isDemo,
        )
    }
}
