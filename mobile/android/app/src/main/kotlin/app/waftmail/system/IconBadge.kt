package app.waftmail.system

import android.net.Uri
import android.os.Bundle
import androidx.core.net.toUri
import app.waftmail.stores.app

/**
 * The number on the app's icon. Android has no such thing, only a dot while there is a notification; the
 * home screens of Huawei and Honor do.
 */
object IconBadge {
    private val place: Uri? by lazy {
        listOf("com.huawei.android.launcher.settings", "com.hihonor.android.launcher.settings")
            .firstOrNull { app.context.packageManager.resolveContentProvider(it, 0) != null }?.let { "content://$it/badge/".toUri() }
    }
    val isSupported get() = place != null
    private var shown = -1

    fun show(count: Int) {
        val place = place ?: return
        if (count == shown) return
        shown = count
        val badge = Bundle().apply {
            putString("package", app.context.packageName)
            putString("class", "app.waftmail.MainActivity")
            putInt("badgenumber", count)
        }
        runCatching { app.context.contentResolver.call(place, "change_badge", null, badge) }
    }
}
