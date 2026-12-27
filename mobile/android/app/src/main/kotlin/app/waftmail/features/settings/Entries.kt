package app.waftmail.features.settings

import androidx.annotation.StringRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import app.waftmail.R
import app.waftmail.stores.Question
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.SheetSize
import app.waftmail.stores.app
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.CardShape
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellValue
import app.waftmail.ui.HoldSheet
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Mark
import app.waftmail.ui.Motion
import app.waftmail.ui.OnBack
import app.waftmail.ui.RequestSoon
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Semibold
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.aboveKeyboard
import app.waftmail.ui.cardRow
import app.waftmail.ui.colors
import app.waftmail.ui.gliding
import app.waftmail.ui.plural
import app.waftmail.ui.str
import app.waftmail.ui.text

/** Something with a name and a text that is written once and used again: a template, a quick reply, a tone. */
data class Entry(val id: String, val name: String = "", val text: String = "")

/** A list of them, with what can be done to it. How it is kept is the page's own. */
class Entries(
    /** Different for each list of a page. */
    val key: String,
    /** What the row that adds one says, and what the field for its text asks for. */
    @param:StringRes val new: Int, @param:StringRes val prompt: Int, val nameLimit: Int, val textLimit: Int = Int.MAX_VALUE,
    /** There is no room for more. */
    val most: Int = Int.MAX_VALUE,
    private val makeId: () -> String, private val read: () -> List<Entry>, private val write: (List<Entry>) -> Unit,
) {
    val all: List<Entry> get() = read()

    fun add() = edit(Entry(makeId()))
    fun edit(entry: Entry) = app.router.present(SheetRoute.Own("$key/${entry.id}", SheetSize.Medium) { EntrySheet(entry, this) })

    fun keep(entry: Entry) = write(if (all.any { it.id == entry.id }) all.map { if (it.id == entry.id) entry else it } else all + entry)

    fun remove(entry: Entry) {
        val at = all.indexOf(entry)
        if (at < 0) return
        write(all - entry)
        app.toasts.show(text(R.string.deleted_entry, entry.name), R.drawable.ic_delete) { write(all.toMutableList().apply { add(minOf(at, size), entry) }) }
    }

    fun arrange(ids: List<String>) = write(all.sortedBy { ids.indexOf(it.id) })
    fun move(entry: Entry, by: Int) = arrange(all.map { it.id }.toMutableList().apply { add(indexOf(entry.id) + by, removeAt(indexOf(entry.id))) })
}

/** The heading of a card that is drawn row by row. */
fun LazyListScope.title(words: String) = item(key = "title $words") {
    Text(words, gliding().fillMaxWidth().padding(start = 32.dp, end = 32.dp, bottom = 7.dp).semantics { heading() }, 13.sp, Semibold, colors.ink2)
}

/** The word of explanation below such a card. */
fun LazyListScope.note(words: String) = item(key = "note $words") {
    Text(words, gliding().padding(start = 32.dp, end = 32.dp, top = 8.dp, bottom = 22.dp), 13.sp, color = colors.ink3, lineSpacing = 2.5f)
}

/**
 * The card of a list of entries. A tap opens one, pushing it to the left deletes it, and held it can be
 * dragged to another place. [push]: what pushing it to the right does.
 */
fun LazyListScope.entries(
    entries: Entries, reordering: Reordering, showsTexts: Boolean = false, chosen: String? = null, push: @Composable (Entry) -> Push? = { null },
) {
    val all = entries.all
    val hasRoom = all.size < entries.most
    fun key(entry: Entry) = "${entries.key}/${entry.id}"
    itemsIndexed(reordering.arranged(all, ::key), { _, entry -> key(entry) }) { at, entry ->
        EntryRow(entries, entry, key(entry), all.map(::key), at == 0, at == all.lastIndex && !hasRoom, reordering, showsTexts, entry.id == chosen, push(entry))
    }
    if (hasRoom) item(key = "${entries.key}/add") {
        Box(gliding().cardRow(all.isEmpty(), true, 16.dp)) { ActionCell(str(entries.new), onClick = entries::add) }
    }
}

@Composable
private fun LazyItemScope.EntryRow(
    entries: Entries, entry: Entry, key: String, keys: List<String>, isFirst: Boolean, isLast: Boolean, reordering: Reordering, showsText: Boolean, isChosen: Boolean, push: Push?,
) {
    val isMoving = reordering.isMoving(key)
    val rise by animateFloatAsState(if (reordering.isInHand(key)) 1f else 0f, Motion.quick())
    val delete = Push(R.drawable.ic_delete, colors.danger, str(R.string.delete), leaves = true) { entries.remove(entry) }
    val up = CustomAccessibilityAction(str(R.string.move_up)) { entries.move(entry, -1).let { true } }
    val down = CustomAccessibilityAction(str(R.string.move_down)) { entries.move(entry, 1).let { true } }
    val actions = listOfNotNull(up.takeIf { !isFirst }, down.takeIf { key != keys.last() }, push?.action, delete.action)
    Box(
        gliding(!isMoving).zIndex(if (isMoving) 1f else 0f)
            .then(reordering.handle(key, keys) { order -> entries.arrange(order.map { it.substringAfter('/') }) }),
    ) {
        // The card goes on where the row was taken from.
        if (isMoving) Box(Modifier.matchParentSize().cardRow(isFirst, isLast, 16.dp))
        Box(Modifier.padding(horizontal = 16.dp).graphicsLayer {
            translationY = reordering.shift(key)
            scaleX = 1 + 0.02f * rise
            scaleY = 1 + 0.02f * rise
            shadowElevation = 12.dp.toPx() * rise
            shape = CardShape
        }.cardRow(isFirst || isMoving, isLast || isMoving, 16.dp, margin = 0.dp)) {
            PushableRow(delete, push) {
                Cell(
                    entry.name, entry.text.takeIf { showsText },
                    Modifier.semantics {
                        customActions = actions
                        if (isChosen) selected = true
                    },
                    onClick = { entries.edit(entry) },
                ) {
                    if (isChosen) CellValue(mark = Mark.Tick)
                    CellValue()
                }
            }
        }
    }
}

private class Draft(entry: Entry) {
    var name by mutableStateOf(entry.name)
    var text by mutableStateOf(entry.text)
}

/** Edits an entry. The tick keeps the changes; closing leaves everything as it was. */
@Composable
private fun EntrySheet(entry: Entry, entries: Entries) {
    val sheet = LocalSheet.current
    val isNew = remember { entries.all.none { it.id == entry.id } }
    val draft = remember { Draft(entry) }
    val (first, second) = remember { FocusRequester() to FocusRequester() }
    val excess = when {
        draft.name.length > entries.nameLimit -> plural(R.plurals.the_name_can_have_up_to, entries.nameLimit, entries.nameLimit)
        draft.text.length > entries.textLimit -> plural(R.plurals.the_content_can_have_up_to, entries.textLimit, entries.textLimit)
        else -> null
    }
    val isChanged = draft.name != entry.name || draft.text != entry.text
    HoldSheet(isChanged)
    OnBack(isChanged) { app.toasts.ask(Question(text(R.string.discard_changes), null, text(R.string.discard), isDestructive = true) { sheet?.close() }) }
    if (isNew) first.RequestSoon()
    fun save() {
        sheet?.close()
        val name = draft.name.trim()
        val words = draft.text.trim()
        // Nothing was written: there is nothing to add.
        if (isNew && name.isEmpty() && words.isEmpty()) return
        val changed = entry.copy(name = name.ifEmpty { text(R.string.untitled) }, text = words)
        if (changed != entry) entries.keep(changed)
    }
    Column(Modifier.fillMaxSize()) {
        SheetHeader(if (isNew) str(R.string.text_new) else entry.name) { RoundButton(R.drawable.ic_check, str(R.string.done), isProminent = true, isEnabled = excess == null, onClick = ::save) }
        Column(Modifier.fillMaxSize().aboveKeyboard().verticalScroll(rememberScrollState()).padding(top = 4.dp, bottom = 18.dp)) {
            CellGroup(footer = excess, footerColor = colors.danger) {
                TitledField(str(R.string.name), draft::name, str(R.string.name), FieldKind.Words, focus = first, onNext = second::requestFocus)
                TextCell(str(R.string.content), draft::text, str(entries.prompt), second)
            }
            if (!isNew) WideButton(str(R.string.delete), Modifier.padding(horizontal = 16.dp).fillMaxWidth(), ButtonKind.DestructiveSoft) {
                sheet?.close()
                entries.remove(entry)
            }
        }
    }
}
