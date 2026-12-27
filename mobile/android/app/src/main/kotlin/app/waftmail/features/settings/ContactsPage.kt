package app.waftmail.features.settings

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.core.ContactImport
import app.waftmail.core.CoreError
import app.waftmail.stores.Composition
import app.waftmail.stores.Question
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.app
import app.waftmail.system.Clipboard
import app.waftmail.system.Keep
import app.waftmail.ui.Avatar
import app.waftmail.ui.BarIcon
import app.waftmail.ui.BlankState
import app.waftmail.ui.Cell
import app.waftmail.ui.CellList
import app.waftmail.ui.Field
import app.waftmail.ui.Icon
import app.waftmail.ui.Keys
import app.waftmail.ui.OnDeck
import app.waftmail.ui.RoundButton
import app.waftmail.ui.atBottomEdge
import app.waftmail.ui.cardRow
import app.waftmail.ui.colors
import app.waftmail.ui.fadedBottom
import app.waftmail.ui.floating
import app.waftmail.ui.gliding
import app.waftmail.ui.pluralText
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The people the user writes with: found by name, written to with a tap, carried over as CSV. */
@Composable
fun ContactsPage() {
    val store = app.router.memory(Route.Settings(SettingsPage.Contacts)) { ContactStore() }
    val query = rememberTextFieldState()
    val typed = query.text.toString()
    val all = store.book
    val found = all?.matching(typed)
    val opening = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { file -> if (file != null) app.attempt { store.import(file) } }
    val menu = rememberMenu {
        item(text(R.string.import_csv), R.drawable.ic_file_open) { opening.launch(arrayOf("text/*", "application/csv", "application/vnd.ms-excel")) }
        item(text(R.string.export_csv), R.drawable.ic_download, isEnabled = store.book.let { it != null && it.count > 0 }) { app.attempt { store.export() } }
    }
    LaunchedEffect(app.mailRevision) { app.attempt { store.load() }.join() }
    CellList(
        str(R.string.contacts), bottom = 72.dp, trailing = { RoundButton(R.drawable.ic_more_horiz, str(R.string.import_and_export), menu.anchor, onClick = menu::open) },
        above = {
            Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().fadedBottom(colors.group).atBottomEdge().padding(start = 20.dp, end = 20.dp, top = 22.dp), Alignment.Center) {
                OnDeck { SearchPill(query) }
            }
        },
    ) {
        if (found == null) return@CellList
        if (found.count == 0) {
            item(key = "blank") {
                if (all.count == 0) BlankState(str(R.string.no_contacts_yet), str(R.string.people_you_exchange_mail_with_show)) else BlankState(str(R.string.no_results_for, typed.trim()))
            }
            return@CellList
        }
        val hasBoth = found.frequent.isNotEmpty() && found.others.isNotEmpty()
        if (hasBoth) title(text(R.string.frequent))
        people(found.frequent)
        if (hasBoth) {
            item(key = "gap") { Box(Modifier.padding(top = 22.dp)) }
            title(text(R.string.others))
        }
        people(found.others)
        if (typed.isEmpty()) note(text(R.string.contacts_come_from_your_mail_and))
    }
}

/** Looks like the one at the bottom of the lists, which leads to the search of the mail. */
@Composable
private fun SearchPill(query: TextFieldState) {
    val focus = LocalFocusManager.current
    Row(
        Modifier.widthIn(max = 520.dp).floating(CircleShape).fillMaxWidth().height(48.dp).padding(start = 16.dp, end = 6.dp),
        Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
    ) {
        Icon(R.drawable.ic_search, size = 22.dp)
        Field(query, str(R.string.name_or_email), Modifier.weight(1f).onEditEnd(), keyboard = Keys.plain(ImeAction.Search), placeholderColor = colors.ink2, onAction = focus::clearFocus)
        if (query.text.isNotEmpty()) BarIcon(R.drawable.ic_cancel_fill, str(R.string.clear), width = 36.dp, height = 36.dp, iconSize = 19.dp, tint = colors.ink4, onClick = query::clearText)
    }
}

private fun LazyListScope.people(people: List<ContactBook.Person>) = itemsIndexed(people, { _, person -> person.email }, { _, _ -> "person" }) { at, person ->
    val menu = rememberMenu {
        item(text(R.string.write_message), R.drawable.ic_edit_square) { write(person) }
        item(text(R.string.show_messages), R.drawable.ic_search) { app.router.push(Route.Search(person.email)) }
        item(text(R.string.copy_address), R.drawable.ic_content_copy) {
            Clipboard.put(person.email)
            app.toasts.show(text(R.string.copied_3, person.email), R.drawable.ic_content_copy)
        }
    }
    Box(gliding().cardRow(at == 0, at == people.lastIndex, 60.dp)) {
        Cell(
            person.title, person.email.takeIf { person.name.isNotEmpty() }, menu.anchor, icon = { Avatar(person.name, person.email, size = 32.dp) },
            onLongClick = menu::open, onClick = { write(person) },
        ) { Icon(R.drawable.ic_edit_square, size = 21.dp, tint = colors.brandText) }
    }
}

private fun write(person: ContactBook.Person) {
    // In quotes, since a name may contain a comma.
    val name = person.name.replace("\"", "")
    app.router.compose(Composition.New(to = listOf(if (name.isEmpty()) person.email else "\"$name\" <${person.email}>")))
}

private class ContactStore {
    var book by mutableStateOf<ContactBook?>(null)
        private set

    suspend fun load() {
        book = ContactBook.load()
    }

    suspend fun export() {
        val csv = book?.csv ?: return
        val kept = Keep.file(text(R.string.waft_contacts) + ".csv", "text/csv") { it.write(csv.toByteArray()) }
        app.toasts.show(text(R.string.saved_to_downloads, kept.name), R.drawable.ic_download)
    }

    suspend fun import(file: Uri) {
        val csv = read(file)
        val found = app.core.previewContactImport(csv)
        if (found.added == 0) return app.toasts.show(if (found.duplicates > 0) text(R.string.theyre_all_in_your_contacts_already) else text(R.string.no_contacts_to_import_in_this), R.drawable.ic_group)
        app.toasts.ask(Question(pluralText(R.plurals.import_contacts, found.added, found.added), skipped(found), text(R.string.confirm_import)) {
            app.attempt {
                val imported = app.core.importContacts(csv)
                load()
                app.toasts.show(pluralText(R.plurals.imported_contacts, imported.added, imported.added), R.drawable.ic_group)
            }
        })
    }

    private suspend fun read(file: Uri): String = withContext(Dispatchers.IO) {
        val bytes = app.context.contentResolver.openAssetFileDescriptor(file, "r")?.use { source ->
            if (source.length > LIMIT) throw CoreError(text(R.string.this_file_is_too_large_a))
            source.createInputStream().use { it.readBytes() }
        }
        bytes?.let(ContactBook::text) ?: throw CoreError(text(R.string.this_file_cant_be_read_save))
    }

    private fun skipped(found: ContactImport): String? = when {
        found.duplicates == 0 && found.invalid == 0 -> null
        found.invalid == 0 -> pluralText(R.plurals.duplicates_will_be_skipped, found.duplicates, found.duplicates)
        found.duplicates == 0 -> pluralText(R.plurals.invalid_entries_will_be_skipped, found.invalid, found.invalid)
        else -> text(R.string.to_be_skipped_duplicate_invalid, found.duplicates, found.invalid)
    }

    private companion object {
        const val LIMIT = 5 shl 20
    }
}
