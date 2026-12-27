package app.waftmail.features.mailbox

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.core.Folder
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.CellGroup
import app.waftmail.ui.FieldCell
import app.waftmail.ui.FittedSheet
import app.waftmail.ui.Haptic
import app.waftmail.ui.HoldSheet
import app.waftmail.ui.Keys
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.RequestSoon
import app.waftmail.ui.RoundButton
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Spinner
import app.waftmail.ui.colors
import app.waftmail.ui.cssColor
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/**
 * The name and the colour of a folder, or of a new one in a mailbox. [threads] go into a new one as soon as
 * it is there.
 */
@Composable
fun FolderSheet(folder: Folder?, accountId: String, name: String, threads: List<ThreadSummary> = emptyList()) {
    val sheet = LocalSheet.current
    val scope = rememberCoroutineScope()
    val typed = remember { TextFieldState(name, TextRange(name.length)) }
    var color by remember { mutableStateOf(if (folder == null) FolderColor.entries[0].css else folder.color?.uppercase().orEmpty()) }
    var problem by remember { mutableStateOf<String?>(null) }
    var isSaving by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    // The name of a label of the service itself is not the user's to change.
    val isEditable = folder?.isEditable(app.account(accountId)) ?: true

    suspend fun change(folder: Folder, wanted: String) {
        if (color.isNotEmpty() && !color.equals(folder.color, ignoreCase = true)) app.core.updateFolder(folder.id, color)
        if (wanted != folder.name) app.core.renameFolder(folder.id, wanted)
        app.reload()
        app.mailChanged()
        sheet?.close()
    }

    suspend fun create(wanted: String) {
        val made = app.mail.makeFolder(wanted, color, accountId)
        if (threads.isEmpty()) {
            sheet?.close()
            return
        }
        // The sheet below asked where to, and this is the answer.
        app.router.dismiss(SheetRoute.Move(threads))
        app.mail.move(threads, made)
    }

    fun save() {
        val wanted = typed.text.toString().trim()
        if (isSaving) return
        if (wanted.isEmpty()) {
            runCatching { focus.requestFocus() }
            return
        }
        isSaving = true
        problem = null
        // The server goes on with it when the sheet is gone.
        scope.launch {
            try {
                if (folder == null) create(wanted) else change(folder, wanted)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                Haptic.warning()
                problem = error.message
                app.reload()
            } finally {
                isSaving = false
            }
        }
    }

    HoldSheet(isSaving)
    FittedSheet({
        // It stays open until the server has answered. A name that is refused is mended at once.
        SheetHeader(if (folder == null) str(R.string.new_folder) else if (isEditable) str(R.string.rename) else folder.name, onClose = if (isSaving) fun() {} else null) {
            if (isSaving) Box(Modifier.size(44.dp), Alignment.Center) { Spinner() } else RoundButton(R.drawable.ic_check, str(R.string.done), isProminent = true, onClick = ::save)
        }
    }) {
        if (isEditable) {
            // What went wrong; else where a new folder goes, for those who have several mailboxes.
            val place = if (folder == null && app.accounts.size > 1) app.account(accountId)?.let { str(R.string.the_folder_will_be_created_in, app.name(it)) } else null
            CellGroup(footer = problem ?: place, footerColor = if (problem != null) colors.danger else colors.ink3) {
                FieldCell(typed, str(R.string.folder_name), keyboard = Keys.sentences(ImeAction.Done), focus = focus, onAction = ::save)
            }
            focus.RequestSoon()
        }
        Row(Modifier.fillMaxWidth().padding(start = 26.dp, end = 26.dp, top = 4.dp, bottom = 26.dp), Arrangement.SpaceBetween) {
            for (choice in FolderColor.entries) ColorDot(choice, color == choice.css) { color = choice.css }
        }
    }
}

@Composable
private fun ColorDot(choice: FolderColor, isOn: Boolean, onClick: () -> Unit) {
    val paint = cssColor(choice.css) ?: colors.brand
    val name = str(choice.title)
    Box(
        Modifier.pressable(corner = 24.dp) {
            Haptic.tick()
            onClick()
        }.semantics {
            contentDescription = name
            selected = isOn
        }.size(44.dp).drawBehind { if (isOn) drawCircle(paint, size.minDimension / 2 + 1.dp.toPx(), style = Stroke(2.5.dp.toPx())) },
        Alignment.Center,
    ) { Box(Modifier.size(38.dp).background(paint, CircleShape)) }
}
