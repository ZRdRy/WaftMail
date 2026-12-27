package app.waftmail.system

import android.content.pm.PackageManager
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import app.waftmail.stores.app
import kotlin.coroutines.resume
import kotlinx.coroutines.suspendCancellableCoroutine

/** What Android lets an app do only once the user has agreed. */
object Permission {
    fun isGranted(name: String): Boolean = app.context.checkSelfPermission(name) == PackageManager.PERMISSION_GRANTED

    /** Asks, unless the user has agreed before. Whoever has declined twice is not shown the question again. */
    suspend fun ask(name: String): Boolean {
        if (isGranted(name)) return true
        val activity = app.activity as? ComponentActivity ?: return false
        return suspendCancellableCoroutine { asking ->
            var launcher: ActivityResultLauncher<String>? = null
            launcher = activity.activityResultRegistry.register("ask $name", ActivityResultContracts.RequestPermission()) { isGranted ->
                launcher?.unregister()
                asking.resume(isGranted)
            }
            asking.invokeOnCancellation { launcher.unregister() }
            launcher.launch(name)
        }
    }
}
