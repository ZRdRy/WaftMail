package app.waftmail.system

import android.content.ContentValues
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import app.waftmail.R
import app.waftmail.core.CoreError
import app.waftmail.stores.app
import app.waftmail.ui.text
import java.io.File
import java.io.OutputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Puts files where the user finds them: among the downloads of the phone, and photos with the other photos. */
object Keep {
    /** The name it got: another file may have the wanted one. */
    class Kept(val name: String, val address: Uri)

    suspend fun file(name: String, type: String = SharedFiles.type(name), write: (OutputStream) -> Unit): Kept =
        put(MediaStore.Downloads.EXTERNAL_CONTENT_URI, name, type, Environment.DIRECTORY_DOWNLOADS, write)

    suspend fun file(file: File, name: String, type: String): Kept = file(name, type) { out -> file.inputStream().use { it.copyTo(out) } }

    suspend fun photo(file: File, name: String, type: String): Kept =
        put(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, name, type, "${Environment.DIRECTORY_PICTURES}/Waft") { out -> file.inputStream().use { it.copyTo(out) } }

    /** Nobody sees it before all of it is there. */
    private suspend fun put(place: Uri, name: String, type: String, folder: String, write: (OutputStream) -> Unit): Kept = withContext(Dispatchers.IO) {
        val resolver = app.context.contentResolver
        val facts = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.MIME_TYPE, type)
            put(MediaStore.MediaColumns.RELATIVE_PATH, folder)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val address = resolver.insert(place, facts) ?: throw CoreError(text(R.string.couldnt_save_the_file_try_again))
        try {
            (resolver.openOutputStream(address) ?: throw CoreError(text(R.string.couldnt_save_the_file_try_again))).use(write)
            resolver.update(address, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
        } catch (error: Exception) {
            resolver.delete(address, null, null)
            throw error
        }
        val kept = resolver.query(address, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
        Kept(kept ?: name, address)
    }
}
