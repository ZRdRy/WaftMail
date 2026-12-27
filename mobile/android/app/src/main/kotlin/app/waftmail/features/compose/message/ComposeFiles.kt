package app.waftmail.features.compose.message

import android.content.ContentResolver
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.compose.runtime.snapshotFlow
import app.waftmail.R
import app.waftmail.core.ComposeAttachment
import app.waftmail.features.compose.message.ComposeModel.Phase
import app.waftmail.mail.fitName
import app.waftmail.stores.app
import app.waftmail.system.SharedFiles
import app.waftmail.ui.Haptic
import app.waftmail.ui.text
import java.io.File
import java.io.FileNotFoundException
import java.io.InputStream
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A file that goes with the message. */
data class ComposeFile(
    val name: String, val mimeType: String, val size: Long? = null,
    /** `null` while it is still being read. */
    val attachment: ComposeAttachment? = null,
    /** The photo it was chosen as, so that choosing it once more takes it out. */
    val photo: String? = null,
    /** Its place among the files of the mail that is forwarded, until it has been fetched. */
    val awaited: Int? = null,
    val id: String = UUID.randomUUID().toString(),
) {
    constructor(copy: ComposeAttachment) : this(copy.filename, copy.mimeType, copy.size ?: (copy.dataBase64.length / 4 * 3L), copy)
}

/** All files together. Mail servers take little more than this. */
private const val MOST = 20L * 1024 * 1024

val ComposeModel.filesSize: Long get() = files.sumOf { it.size ?: 0 }
val ComposeModel.isReadingFiles: Boolean get() = arriving > 0 || files.any { it.attachment == null }

/** Files that were chosen, shared by another app, pasted or dropped, by their content addresses. It ends when all are read. */
fun ComposeModel.attach(addresses: List<Uri>): Job = attach(addresses) { describe(it) }

/** Photos and videos out of the system's own choice, which gives them numbers for names. */
fun ComposeModel.attachPhotos(addresses: List<Uri>) = attach(addresses) { address ->
    val type = app.context.contentResolver.getType(address) ?: "image/jpeg"
    val name = if (type.startsWith("video/")) text(R.string.video) else text(R.string.photo)
    ComposeFile(freeName(name, ending(if (type in HEIC) JPEG else type) ?: "jpg"), type, photo = address.toString())
}

fun ComposeModel.attachPictures(addresses: List<String>) = attach(addresses.map(Uri::parse))

/** The photo that was just taken. */
fun ComposeModel.attachPhoto(photo: File): Job = letIn {
    val file = ComposeFile(freeName(text(R.string.photo), "jpg"), JPEG)
    files = files + file
    launch { read(file) { photo.renameTo(it) || throw FileNotFoundException() } }
}

fun ComposeModel.detach(file: ComposeFile) {
    files = files.filter { it.id != file.id }
}

private fun ComposeModel.attach(addresses: List<Uri>, name: (Uri) -> ComposeFile): Job {
    // Nothing but what another app hands out itself: a path could lead to the app's own files.
    val own = addresses.filter { it.scheme == ContentResolver.SCHEME_CONTENT }
    return letIn {
        for (address in own) {
            val file = withContext(Dispatchers.IO) { runCatching { name(address) }.getOrElse { ComposeFile(text(R.string.attachments_2), "application/octet-stream") } }
            files = files + file
            launch { read(file) { copy(address, it, file.mimeType) } }
        }
    }
}

/** Lets files in as soon as the message is open: before that, it would be opened over them. */
private fun ComposeModel.letIn(bring: suspend CoroutineScope.() -> Unit): Job = app.scope.launch {
    arriving++
    try {
        snapshotFlow { phase }.first { it != Phase.Opening }
        bring()
    } finally {
        arriving--
    }
}

/** The name with a number, if there is already a file called that. */
private fun ComposeModel.freeName(name: String, ending: String): String {
    val taken = files.mapTo(HashSet()) { it.name }
    return generateSequence(1) { it + 1 }.map { if (it == 1) "$name.$ending" else "$name $it.$ending" }.first { it !in taken }
}

private class TooLarge : Exception()

/** Reads a file into a copy, which is kept with the mail until the message is sent. */
private suspend fun ComposeModel.read(file: ComposeFile, write: (File) -> Unit) {
    val copy = File(app.context.cacheDir, "compose/${file.id}")
    try {
        withContext(Dispatchers.IO) {
            copy.parentFile?.mkdirs()
            write(copy)
        }
        if (filesSize + copy.length() > MOST) throw TooLarge()
        val staged = app.core.stageAttachment(copy.path)
        val type = if (file.mimeType in HEIC) JPEG else file.mimeType
        files = files.map { if (it.id == file.id) it.copy(mimeType = type, size = staged.size, attachment = ComposeAttachment(it.name, type, "", staged.stagedId, staged.size)) else it }
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (error: Exception) {
        detach(file)
        Haptic.warning()
        app.toasts.show(if (error is TooLarge) text(R.string.is_too_big_attachments_can_total, file.name) else text(R.string.couldnt_read_choose_it_again, file.name), R.drawable.ic_error, 6.0)
    } finally {
        copy.delete()
    }
}

private fun copy(address: Uri, copy: File, type: String) {
    val resolver = app.context.contentResolver
    if (type in HEIC) {
        // Everybody can open a JPEG.
        val photo = ImageDecoder.decodeBitmap(ImageDecoder.createSource(resolver, address)) { decoder, _, _ -> decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE }
        copy.outputStream().use { photo.compress(Bitmap.CompressFormat.JPEG, 90, it) }
        return
    }
    (resolver.openInputStream(address) ?: throw FileNotFoundException()).use { it.copy(copy) }
}

/** Gives up once it cannot fit in any case: a film would fill the phone first. */
private fun InputStream.copy(to: File) = to.outputStream().use { out ->
    val buffer = ByteArray(1 shl 16)
    var size = 0L
    while (true) {
        val count = read(buffer)
        if (count < 0) break
        size += count
        if (size > MOST) throw TooLarge()
        out.write(buffer, 0, count)
    }
}

/** What the app it comes from says about a file. */
private fun describe(address: Uri): ComposeFile {
    val resolver = app.context.contentResolver
    val type = resolver.getType(address)
    val given = resolver.query(address, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
    val name = fitName(given ?: "").ifEmpty { if (type?.startsWith("image/") == true) text(R.string.image) else text(R.string.attachments_2) }
    val known = SharedFiles.type(name)
    val wanted = type?.takeIf { it in HEIC || known == UNKNOWN && it != UNKNOWN } ?: known
    val ending = ending(if (wanted in HEIC) JPEG else wanted)
    return ComposeFile(if (ending == null || wanted == known && known !in HEIC) name else "${if (wanted in HEIC) name.substringBeforeLast('.') else name}.$ending", wanted)
}

private fun ending(type: String): String? = if (type == JPEG) "jpg" else MimeTypeMap.getSingleton().getExtensionFromMimeType(type)

private const val JPEG = "image/jpeg"
private const val UNKNOWN = "application/octet-stream"
private val HEIC = setOf("image/heic", "image/heif")
