package app.waftmail.features.accounts

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.stores.app
import app.waftmail.ui.BarIcon
import app.waftmail.ui.CellGroup
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.HoldSheet
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.SheetFooter
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The key the backup of the logins is sealed with. Waft shows it once; the user keeps it. */
object RecoveryKey {
    const val PROMPT = "wv1-…"
    private const val LONGEST_FILE = 4_096
    private val form = Regex("wv1-[A-Za-z0-9_-]+")

    /** The key in the words around it, or all of them if there is none: the mail code says what is wrong with it. */
    fun within(words: String): String = form.find(words)?.value ?: words.trim()

    suspend fun write(key: String, file: Uri) = withContext(Dispatchers.IO) {
        val out = app.context.contentResolver.openOutputStream(file) ?: error(file)
        out.use { it.write("$key\n".toByteArray()) }
    }

    suspend fun read(file: Uri): String = withContext(Dispatchers.IO) {
        val input = app.context.contentResolver.openInputStream(file) ?: error(file)
        input.use { source ->
            val start = ByteArray(LONGEST_FILE)
            var count = 0
            while (count < start.size) count += source.read(start, count, start.size - count).takeIf { it > 0 } ?: break
            within(String(start, 0, count))
        }
    }
}

/** Asks for the recovery key: typed, pasted, or read from the file it was saved to. */
@Composable
fun RecoveryKeyFields(state: TextFieldState, focus: EntryFocus, footer: String, onGo: () -> Unit) {
    val clipboard = remember { ClipboardWatch(includingEarlier = true) }
    val open = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { file ->
        if (file != null) app.scope.launch {
            runCatching { RecoveryKey.read(file) }.onSuccess { state.words = it }.onFailure { app.toasts.show(text(R.string.couldnt_read_this_file), R.drawable.ic_error) }
        }
    }
    CellGroup(footer = footer) {
        SecretCell(
            str(R.string.recovery_key), state, RecoveryKey.PROMPT, EntryField.Secret, focus, clipboard, isKnown = false, action = ImeAction.Go,
            another = { BarIcon(R.drawable.ic_file_open, str(R.string.read_from_file), width = 36.dp, iconSize = 21.dp, tint = colors.ink3) { open.launch(arrayOf("text/*")) } },
            onAction = onGo,
        )
    }
}

/** Asks for the recovery key and goes on with it. */
@Composable
fun RecoveryKeySheet(title: String, confirm: String, model: BackupModel, goOn: suspend (String) -> Unit) {
    val sheet = LocalSheet.current
    val key = remember { TextFieldState() }
    val job = remember { SheetJob() }
    val focus = rememberEntryFocus()
    fun run() {
        val typed = RecoveryKey.within(key.words)
        if (typed.isEmpty()) return focus.goTo(EntryField.Secret)
        job.run(model::explain) {
            goOn(typed)
            model.load()
            sheet?.close()
        }
    }
    LaunchedEffect(Unit) { focus.goTo(EntryField.Secret) }
    HoldSheet(job.isRunning)
    FittedSheet({ SheetHeader(title) }, { SheetFooter { WideButton(if (job.isRunning) str(R.string.one_moment) else confirm, isBusy = job.isRunning, onClick = ::run) } }) {
        RecoveryKeyFields(key, focus, str(R.string.the_recovery_key_isnt_saved_on), ::run)
        SheetIssue(job)
    }
}

/** What went wrong with what a sheet was asked to do. */
@Composable
fun SheetIssue(job: SheetJob) = Appearing(job.issue) { IssueCard(it, Modifier.padding(bottom = 14.dp)) }
