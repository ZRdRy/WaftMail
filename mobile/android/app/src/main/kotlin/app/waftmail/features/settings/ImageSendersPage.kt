package app.waftmail.features.settings

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.stores.app
import app.waftmail.ui.BlankState
import app.waftmail.ui.Cell
import app.waftmail.ui.CellList
import app.waftmail.ui.cardRow
import app.waftmail.ui.colors
import app.waftmail.ui.gliding
import app.waftmail.ui.str
import app.waftmail.ui.text

/** The senders whose pictures always show. */
@Composable
fun ImageSendersPage() {
    val list = remember { ImageSenders() }
    LaunchedEffect(Unit) { app.attempt { list.load() } }
    CellList(str(R.string.images_allowed)) {
        val senders = list.senders ?: return@CellList
        if (senders.isEmpty()) {
            item(key = "blank") { BlankState(str(R.string.no_senders_allowed_yet), str(R.string.when_you_show_images_in_a), gliding()) }
            return@CellList
        }
        items(senders, { it }) { sender ->
            val push = Push(R.drawable.ic_visibility_off, colors.danger, str(R.string.remove_2), leaves = true) { list.remove(sender) }
            Box(gliding().cardRow(sender == senders.first(), sender == senders.last(), 16.dp)) {
                PushableRow(push) { Cell(sender, modifier = Modifier.semantics { customActions = listOf(push.action) }, onClick = push.run) }
            }
        }
        note(text(R.string.swipe_left_or_tap_to_remove))
    }
}

private class ImageSenders {
    var senders by mutableStateOf<List<String>?>(null)
        private set

    suspend fun load() {
        senders = app.core.allowedImageSenders()
    }

    fun remove(sender: String) {
        val at = senders.orEmpty().indexOf(sender)
        if (at < 0) return
        senders = senders.orEmpty() - sender
        app.attempt {
            try {
                app.core.revokeImageSender(sender)
            } catch (error: Exception) {
                insert(sender, at)
                throw error
            }
        }
        app.toasts.show(text(R.string.removed, sender), R.drawable.ic_visibility_off) {
            insert(sender, at)
            app.attempt { app.core.allowImageSender(sender) }
        }
    }

    private fun insert(sender: String, at: Int) {
        senders = senders.orEmpty().toMutableList().apply { add(minOf(at, size), sender) }
    }
}
