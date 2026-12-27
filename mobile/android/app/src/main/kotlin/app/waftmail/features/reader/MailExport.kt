package app.waftmail.features.reader

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.CoreError
import app.waftmail.core.MessageDetail
import app.waftmail.core.Participant
import app.waftmail.mail.MailBody
import app.waftmail.mail.fitName
import app.waftmail.stores.app
import app.waftmail.system.Clipboard
import app.waftmail.system.Keep
import app.waftmail.ui.BlankState
import app.waftmail.ui.DateText
import app.waftmail.ui.Haptic
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Selectable
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.orNoSubject
import app.waftmail.ui.sheetBottom
import app.waftmail.ui.str
import app.waftmail.ui.text

/** Keeps a message outside Waft: as a file, or on the clipboard. */
object MailExport {
    /** The message as it could be opened by any mail app. */
    fun saveOriginal(message: MessageDetail) {
        app.attempt {
            val source = app.core.rawSource(message.id)
            Keep.file("${fileName(message)}.eml", "message/rfc822") { it.write(source.toByteArray()) }
            Haptic.success()
            app.toasts.show(text(R.string.original_saved_to_downloads), R.drawable.ic_download)
        }
    }

    /** The words alone, as a text file. */
    fun saveText(mail: MailBody) {
        app.attempt {
            mail.load()
            (mail.phase as? MailBody.Phase.Failed)?.let { throw CoreError(it.reason) }
            val words = "${facts(mail.message)}\n\n${mail.content.text}\n"
            Keep.file("${fileName(mail.message)}.txt", "text/plain") { it.write(words.toByteArray()) }
            Haptic.success()
            app.toasts.show(text(R.string.text_saved_to_downloads), R.drawable.ic_description)
        }
    }

    fun copyFacts(message: MessageDetail) {
        Clipboard.put(facts(message))
        Haptic.tap()
        app.toasts.show(text(R.string.copied_sender_subject_and_date), R.drawable.ic_content_copy)
    }

    private fun fileName(message: MessageDetail) = fitName(message.subject.orNoSubject).trimEnd('.').take(80).ifEmpty { text(R.string.word_message) }

    /** Who wrote it, what about and when. */
    private fun facts(message: MessageDetail) = listOf(person(message.from), message.subject, DateText.exact(message.date)).filter { it.isNotEmpty() }.joinToString("\n")

    fun person(person: Participant): String = if (person.name.isEmpty()) person.email else "${person.name} <${person.email}>"
}

/** How a message was sent: the text it is made of. */
@Composable
fun SourceSheet(message: MessageDetail) {
    val read by produceState<Result<String>?>(null) { value = runCatching { app.core.rawSource(message.id).replace("\r\n", "\n") } }
    val source = read?.getOrNull()
    Column(Modifier.fillMaxSize()) {
        SheetHeader(str(R.string.original_message)) {
            RoundButton(R.drawable.ic_content_copy, str(R.string.copy_2), isEnabled = source != null) {
                Clipboard.put(source.orEmpty())
                Haptic.tap()
                app.toasts.show(text(R.string.original_message_copied), R.drawable.ic_content_copy)
            }
        }
        when {
            read == null -> Box(Modifier.weight(1f).fillMaxWidth(), Alignment.Center) { Spinner() }
            source == null -> BlankState(str(R.string.couldnt_read_the_original_message), read?.exceptionOrNull()?.message)
            else -> Selectable(Modifier.weight(1f)) {
                // Only the lines in view are laid out.
                LazyColumn(Modifier.fillMaxWidth(), contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 4.dp, bottom = 30.dp)) {
                    items(source.lines()) { Text(it, size = 12.sp, isMono = true) }
                }
            }
        }
        Box(Modifier.sheetBottom())
    }
}
