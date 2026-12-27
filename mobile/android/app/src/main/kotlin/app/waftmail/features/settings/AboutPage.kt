package app.waftmail.features.settings

import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.net.toUri
import app.waftmail.BuildConfig
import app.waftmail.R
import app.waftmail.mail.MailLinks
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Bold
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.CellValue
import app.waftmail.ui.Logo
import app.waftmail.ui.Mark
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.str
import app.waftmail.ui.text

/** The version, where the code is, what Waft keeps on the phone, and who gets to see it. */
@Composable
fun AboutPage() {
    val storage = app.router.memory(Route.Settings(SettingsPage.About)) { Storage() }
    LaunchedEffect(app.mailRevision) { storage.load() }
    CellPage(str(R.string.about), beside = {
        CellGroup(footer = str(R.string.downloaded_mail_drafts_and_keys_stay)) {
            val kept = storage.kept
            Cell(str(R.string.messages_on_this_phone), kept?.let { str(R.string.text_2, it.messages) } ?: " ", Modifier.semantics(mergeDescendants = true) {}) { CellValue(kept?.let { size(it.bytes) }, Mark.None) }
            ActionCell(str(R.string.clear_attachment_cache), !storage.isClearing && kept?.clearable?.isNotEmpty() == true, storage::clear) { if (storage.isClearing) Spinner() }
        }
    }) {
        CellGroup {
            Column(
                Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 22.dp, bottom = 18.dp).semantics(mergeDescendants = true) {},
                Arrangement.spacedBy(3.dp), Alignment.CenterHorizontally,
            ) {
                Logo(76.dp, Modifier.padding(bottom = 9.dp))
                Text("Waft", size = 19.sp, weight = Bold)
                Text(str(R.string.email_made_lighter), size = 14.sp, color = colors.ink3)
                Text(str(R.string.version, BuildConfig.VERSION_NAME), size = 14.sp, color = colors.ink3)
            }
        }
        CellGroup {
            ActionCell(str(R.string.whats_new), onClick = { app.router.present(SheetRoute.ReleaseNotes) })
            ActionCell(str(R.string.view_source_code_on_github), onClick = { MailLinks.show("https://github.com/peng2132/WaftMail".toUri()) })
        }
    }
}

private fun size(bytes: Long): String = Formatter.formatShortFileSize(app.context, bytes)

/** What the mail on the phone takes up. */
private class Storage {
    class Kept(
        val messages: Long, val bytes: Long,
        /** The mailboxes whose attachments can be fetched from the server again. */
        val clearable: List<String>,
    )

    var kept by mutableStateOf<Kept?>(null)
        private set
    var isClearing by mutableStateOf(false)
        private set

    suspend fun load() {
        val (messages, bytes) = runCatching { app.core.cacheStats() }.getOrNull() ?: return
        val files = app.accounts.mapNotNull { account -> runCatching { app.core.storageInfo(account.id) }.getOrNull()?.let { account.id to it } }
        kept = Kept(messages, bytes + files.sumOf { it.second.attachmentBytes }, files.filter { it.second.canClear && it.second.attachmentBytes > 0 }.map { it.first })
    }

    fun clear() {
        val mailboxes = kept?.clearable ?: return
        isClearing = true
        app.attempt {
            try {
                val freed = mailboxes.sumOf { app.core.clearStorage(it, olderBodies = false).reclaimedBytes }
                load()
                app.toasts.show(text(R.string.freed, size(freed)), R.drawable.ic_hard_drive)
            } finally {
                isClearing = false
            }
        }
    }
}
