package app.waftmail.system

import android.content.ClipData
import android.content.Intent
import android.net.Uri
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import app.waftmail.stores.app
import java.io.File

/** Files of the app that another one may have a look at, or fill in. */
object SharedFiles {
    /** For what is made only to be handed on. The system clears it when it needs the room. */
    val folder: File get() = File(app.context.cacheDir, "shared").apply { mkdirs() }

    fun address(file: File): Uri = FileProvider.getUriForFile(app.context, "${app.context.packageName}.files", file)

    fun type(name: String): String = MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"

    /** An intent that hands files over: to one app to open, or to share. */
    fun intent(action: String, file: File, type: String = type(file.name)): Intent {
        val address = address(file)
        return Intent(action).apply {
            if (action == Intent.ACTION_VIEW) setDataAndType(address, type) else setType(type).putExtra(Intent.EXTRA_STREAM, address)
            clipData = ClipData.newRawUri(file.name, address)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
    }
}
