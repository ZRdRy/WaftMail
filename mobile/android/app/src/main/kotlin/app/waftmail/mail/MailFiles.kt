package app.waftmail.mail

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ComponentName
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Intent
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import androidx.compose.runtime.mutableStateSetOf
import app.waftmail.MainActivity
import app.waftmail.R
import app.waftmail.core.AttachmentInfo
import app.waftmail.core.CoreError
import app.waftmail.core.CoreEvent
import app.waftmail.core.CoreText
import app.waftmail.stores.Question
import app.waftmail.stores.app
import app.waftmail.system.Keep
import app.waftmail.system.SharedFiles
import app.waftmail.ui.Haptic
import app.waftmail.ui.pluralText
import app.waftmail.ui.text
import java.io.File
import java.io.FileNotFoundException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** Fetches the files attached to mail, and hands them on. The mail code keeps them under names of its own. */
object MailFiles {
    sealed interface Fetched {
        class Ready(val file: File) : Fetched

        /** Why to ask before opening it, in the mail code's words. */
        class Question(val reason: String) : Fetched
    }

    private val underway = mutableStateSetOf<String>()

    /** Its file is on its way from the server. */
    fun isBusy(attachment: AttachmentInfo) = attachment.id in underway

    private val files = HashMap<String, File>()
    private val turn = Mutex()
    private val opened = Channel<String>(Channel.CONFLATED)

    init {
        app.onEvent { if (it is CoreEvent.OpenFile) opened.trySend(it.path) }
    }

    /** One at a time: the mail code says which file it opened, not which attachment it was. */
    suspend fun fetch(id: String, isConfirmed: Boolean): Fetched {
        files[id]?.takeIf(File::exists)?.let { return Fetched.Ready(it) }
        underway += id
        try {
            // To the end also when nobody waits for it any more: the next one would be given this file.
            return turn.withLock { withContext(NonCancellable) { bring(id, isConfirmed) } }
        } finally {
            underway -= id
        }
    }

    private suspend fun bring(id: String, isConfirmed: Boolean): Fetched {
        opened.tryReceive()
        app.core.openAttachment(id, isConfirmed)?.let { return Fetched.Question(it) }
        // The answer and the news of the file come on separate ways.
        val path = withTimeoutOrNull(3_000) { opened.receive() } ?: throw CoreError(text(R.string.couldnt_open_the_attachment_try_again))
        return Fetched.Ready(File(path).also { files[id] = it })
    }

    private suspend fun file(id: String): File = when (val fetched = fetch(id, isConfirmed = true)) {
        is Fetched.Ready -> fetched.file
        is Fetched.Question -> throw CoreError(fetched.reason)
    }

    /** Opens an attachment with [show], after asking when something about it is suspicious. */
    fun open(attachment: AttachmentInfo, show: suspend (File) -> Unit) {
        app.attempt {
            when (val fetched = fetch(attachment.id, isConfirmed = false)) {
                is Fetched.Ready -> show(fetched.file)
                is Fetched.Question -> {
                    Haptic.warning()
                    val question = "${CoreText.localized(fetched.reason)}\n\n${attachment.filename}"
                    app.toasts.ask(Question(text(R.string.open_this_attachment), question, text(R.string.open_anyway), isDestructive = true) { app.attempt { show(file(attachment.id)) } })
                }
            }
        }
    }

    // Keeping and sharing

    /** The sender's name for it, fit for a file. */
    fun name(attachment: AttachmentInfo): String = fitName(attachment.filename, "_").takeLast(120).ifEmpty { text(R.string.word_attachment) }

    /** What it is: as its sender says, or else by its name. */
    fun type(attachment: AttachmentInfo): String =
        attachment.mimeType.lowercase().takeIf { '/' in it && it != "application/octet-stream" && '*' !in it } ?: SharedFiles.type(name(attachment))

    /** Where another app can read it, or another part of this one. It is fetched when somebody does. */
    fun address(attachment: AttachmentInfo): Uri =
        Uri.Builder().scheme("content").authority(MailFileProvider.authority).appendPath(attachment.id).appendPath(name(attachment)).build()

    /** Puts copies among the downloads. */
    fun save(attachments: List<AttachmentInfo>) = keep(attachments, { Keep.file(file(it.id), name(it), type(it)) }) { saved ->
        if (saved.size == 1) text(R.string.saved_to_downloads, saved[0].name) else pluralText(R.plurals.attachments_saved_to_downloads, saved.size, saved.size)
    }

    /** Puts photos where the other photos are. */
    fun savePhotos(photos: List<AttachmentInfo>) = keep(photos, { Keep.photo(file(it.id), name(it), type(it)) }) { saved ->
        if (saved.size == 1) text(R.string.saved_to_photos) else pluralText(R.plurals.photos_saved_to_photos, saved.size, saved.size)
    }

    private fun keep(attachments: List<AttachmentInfo>, keep: suspend (AttachmentInfo) -> Keep.Kept, words: (List<Keep.Kept>) -> String) {
        app.attempt {
            var problem: Exception? = null
            val saved = attachments.mapNotNull { attachment ->
                try {
                    keep(attachment)
                } catch (error: Exception) {
                    null.also { problem = error }
                }
            }
            if (saved.isEmpty()) problem?.let { throw it }
            Haptic.success()
            if (problem != null) {
                app.toasts.show(text(R.string.saved_attachments_could_not_be_saved, saved.size, attachments.size - saved.size), R.drawable.ic_error, 6.0)
            } else {
                app.toasts.show(words(saved), R.drawable.ic_download)
            }
        }
    }

    fun share(attachment: AttachmentInfo) = open(attachment) {
        val address = address(attachment)
        val send = Intent(Intent.ACTION_SEND).setType(type(attachment)).putExtra(Intent.EXTRA_STREAM, address)
        send.clipData = ClipData.newRawUri(name(attachment), address)
        // Not to a message of our own: 转发这个附件 does that.
        val own = ComponentName(app.context, MainActivity::class.java)
        start(Intent.createChooser(send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION), null).putExtra(Intent.EXTRA_EXCLUDE_COMPONENTS, arrayOf(own)))
    }

    /** Lets another app show it. */
    fun view(attachment: AttachmentInfo) {
        try {
            start(Intent(Intent.ACTION_VIEW).setDataAndType(address(attachment), type(attachment)).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
        } catch (_: ActivityNotFoundException) {
            app.toasts.show(text(R.string.no_app_on_this_device_can), R.drawable.ic_error, 6.0, text(R.string.save_to_downloads)) { save(listOf(attachment)) }
        }
    }

    private fun start(intent: Intent) = app.context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

/** A name without what no file may have in it. */
fun fitName(name: String, between: String = " "): String = name.map { if (it in "/\\:*?\"<>|" || it.isISOControl()) between else "$it" }.joinToString("").trim().trimStart('.')

/**
 * Hands the files of mails to those who were given their address. Whoever reads one waits until it has come
 * from the server. An address says all there is to know about it, so it is good after a restart as well.
 */
class MailFileProvider : ContentProvider() {
    override fun onCreate() = true
    override fun getType(uri: Uri): String = SharedFiles.type(uri.lastPathSegment.orEmpty())

    override fun query(uri: Uri, projection: Array<String>?, selection: String?, selectionArgs: Array<String>?, sortOrder: String?): Cursor {
        val columns = (projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)).filter { it == OpenableColumns.DISPLAY_NAME || it == OpenableColumns.SIZE }
        return MatrixCursor(columns.toTypedArray(), 1).apply {
            addRow(columns.map { if (it == OpenableColumns.DISPLAY_NAME) uri.lastPathSegment else null })
        }
    }

    /** On a thread of the app that reads. Not for the main thread of this one. */
    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        if (mode != "r") throw SecurityException("read only")
        val id = uri.pathSegments.firstOrNull() ?: throw FileNotFoundException()
        val fetched = runCatching {
            runBlocking(Dispatchers.Main) {
                app.start().join()
                MailFiles.fetch(id, isConfirmed = true)
            }
        }.getOrNull()
        val file = (fetched as? MailFiles.Fetched.Ready)?.file ?: throw FileNotFoundException()
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<String>?) = 0
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<String>?) = 0

    companion object {
        val authority get() = "${app.context.packageName}.mail"
    }
}
