package app.waftmail.features.accounts

import android.text.format.Formatter
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.LocalStorageInfo
import app.waftmail.stores.app
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellValue
import app.waftmail.ui.Mark
import app.waftmail.ui.Spinner
import app.waftmail.ui.colors
import app.waftmail.ui.str
import app.waftmail.ui.text

private enum class Part { Attachments, Bodies }

/** What the mailbox keeps on this phone although its server has it too, and giving that space back. */
@Composable
fun StorageGroup(account: Account) {
    var info by remember { mutableStateOf<LocalStorageInfo?>(null) }
    var running by remember { mutableStateOf<Part?>(null) }
    suspend fun load() {
        runCatching { app.core.storageInfo(account.id) }.onSuccess { info = it }
    }
    LaunchedEffect(app.mailRevision, app.settings.syncWindowDays) { load() }

    fun clear(part: Part) {
        running = part
        app.attempt {
            try {
                val done = app.core.clearStorage(account.id, olderBodies = part == Part.Bodies)
                load()
                val note = when {
                    done.reclaimedBytes > 0 -> text(R.string.freed, size(done.reclaimedBytes))
                    done.attachments + done.bodies > 0 -> text(R.string.storage_cleared)
                    else -> text(R.string.nothing_to_clear)
                }
                app.toasts.show(note, R.drawable.ic_hard_drive)
            } finally {
                running = null
            }
        }
    }

    @Composable
    fun Clearing(part: Part, title: String, bytes: Long) =
        Cell(title, color = if (bytes == 0L) colors.ink4 else colors.brandText, isEnabled = bytes > 0 && running == null, onClick = { clear(part) }) {
            if (running == part) Spinner(20.dp, colors.ink3) else CellValue(if (bytes == 0L) str(R.string.none_2) else size(bytes), Mark.None)
        }

    Appearing(info?.takeIf { it.canClear }) { found ->
        CellGroup(str(R.string.local_storage), str(R.string.clears_only_whats_still_on_the)) {
            Clearing(Part.Attachments, str(R.string.clear_attachment_cache), found.attachmentBytes)
            if (app.settings.syncWindowDays != null || found.reclaimableDbBytes > 0) {
                Clearing(Part.Bodies, str(R.string.clear_text_outside_the_sync_range), found.olderBodyBytes + found.reclaimableDbBytes)
            }
        }
    }
}

private fun size(bytes: Long): String = Formatter.formatShortFileSize(app.context, bytes)
