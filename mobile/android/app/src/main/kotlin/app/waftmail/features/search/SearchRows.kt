package app.waftmail.features.search

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.FoundAttachment
import app.waftmail.core.Participant
import app.waftmail.features.mailbox.name
import app.waftmail.mail.fileTint
import app.waftmail.stores.SwipeAction
import app.waftmail.stores.app
import app.waftmail.ui.Avatar
import app.waftmail.ui.BlankState
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.CellIcon
import app.waftmail.ui.DateText
import app.waftmail.ui.Icon
import app.waftmail.ui.Medium
import app.waftmail.ui.RowSwipe
import app.waftmail.ui.Semibold
import app.waftmail.ui.SwipedRow
import app.waftmail.ui.Swiping
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.fileIcon
import app.waftmail.ui.marked
import app.waftmail.ui.orNoSubject
import app.waftmail.ui.plural
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.tappable
import app.waftmail.ui.text
import app.waftmail.ui.tint

private const val RECENT = "recent:"

/** Swiping an earlier search to the left removes it. */
fun removing(model: SearchModel) = Swiping { row, toRight ->
    val words = (row as? String)?.takeIf { it.startsWith(RECENT) }?.removePrefix(RECENT) ?: return@Swiping null
    if (toRight) emptyList() else listOf(removal { model.forget(words) })
}

/** The button behind a row of this area that can go. */
fun removal(run: () -> Unit) = RowSwipe("remove", text(R.string.remove), R.drawable.ic_delete, SwipeAction.Trash.tint, true, run)

/** What the page offers before anything is typed. */
fun LazyListScope.searchStart(model: SearchModel, swiping: Swiping) {
    item("filters") {
        SearchHeading(str(R.string.quick_filters), isFirst = true)
        LazyRow(contentPadding = PaddingValues(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(SearchFilter.entries) { FilterChip(it) { model.filters += it } }
        }
    }
    if (model.frequent.isNotEmpty()) item("people") {
        SearchHeading(str(R.string.frequent_contacts))
        LazyRow(contentPadding = PaddingValues(horizontal = 14.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            items(model.frequent, { it.email }) { person ->
                val name = Participant(person.name, person.email).displayName
                Column(
                    Modifier.pressable(label = name) { model.type(name) }.width(68.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally,
                ) {
                    Avatar(person.name, person.email, size = 52.dp)
                    Text(name.substringBefore(' '), size = 13.sp, color = colors.ink2, lines = 1)
                }
            }
        }
    }
    val recent = app.prefs.recentSearches
    if (recent.isEmpty()) return
    item("recent") {
        SearchHeading(str(R.string.recent_searches), Modifier.animateItem()) {
            Text(str(R.string.clear), Modifier.pressable { app.prefs.recentSearches = emptyList() }, 13.sp, Medium, colors.brandText)
        }
    }
    items(recent, { RECENT + it }) { words ->
        val menu = rememberMenu { item(text(R.string.remove), R.drawable.ic_delete, isDestructive = true) { model.forget(words) } }
        SwipedRow(swiping, RECENT + words, Modifier.animateItem()) {
            ResultCell(words == recent.first(), { model.type(words) }, menu.anchor, onLongClick = menu::open, icon = { CellIcon(R.drawable.ic_history, colors.ink3) }) {
                Text(words, lines = 1)
            }
        }
    }
}

@Composable
private fun FilterChip(filter: SearchFilter, onClick: () -> Unit) = Row(
    Modifier.pressable(corner = 20.dp, onClick = onClick).background(colors.wash, CircleShape).heightIn(min = 40.dp).padding(start = 12.dp, end = 14.dp),
    Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
) {
    Icon(filter.icon, size = 18.dp, tint = colors.brand)
    Text(str(filter.title), size = 15.5.sp, weight = Medium, lines = 1)
}

/** What opening something the search found does. */
class SearchDeeds(val run: (SearchCommand) -> Unit, val open: (MailHit) -> Unit, val openFile: (FoundAttachment) -> Unit)

/** The answer to a search, section by section. */
fun LazyListScope.searchResults(model: SearchModel, answer: SearchAnswer, deeds: SearchDeeds) {
    val words = answer.question.words
    var isFirst = true
    fun <T> section(title: @Composable () -> String, found: List<T>, id: (T) -> String, row: @Composable (T, isFirst: Boolean) -> Unit) {
        if (found.isEmpty()) return
        val isTop = isFirst
        isFirst = false
        item { SearchHeading(title(), isFirst = isTop) }
        items(found, id) { row(it, it == found.first()) }
    }
    section({ str(R.string.go_to) }, answer.commands, { "command:" + it.id }) { command, first ->
        ResultCell(
            first, { deeds.run(command) }, icon = { CellIcon(command.icon) }, trailing = { Icon(R.drawable.ic_arrow_outward, size = 18.dp, tint = colors.ink4) },
        ) { MarkedText(command.title, words) }
    }
    section({ str(R.string.contacts) }, answer.people, { "person:" + it.email }) { person, first ->
        ResultCell(first, { model.type(person.email) }, hint = str(R.string.finds_mail_with_this_person), icon = { Avatar(person.name, person.email, size = 32.dp) }) {
            MarkedText(person.name.ifEmpty { person.email }, words)
            if (person.name.isNotEmpty()) MarkedText(person.email, words, size = 13.sp, color = colors.ink3)
        }
    }
    section({ str(R.string.attachments_2) }, answer.files, { "file:" + it.id }) { file, first ->
        ResultCell(first, { deeds.openFile(file) }, icon = { FileTile(file) }) {
            MarkedText(file.filename, words, overflow = TextOverflow.MiddleEllipsis)
            Text("${Participant(file.fromName, file.fromEmail).displayName} · ${DateText.short(file.date)}", size = 13.sp, color = colors.ink3, lines = 1)
        }
    }
    val count = answer.mail.size
    item("mail") { SearchHeading(if (answer.isCut) plural(R.plurals.mail_2, count, count) else plural(R.plurals.mail_3, count, count), isFirst = isFirst) }
    items(answer.mail, { "mail:" + it.id }, { "mail" }) { hit -> MailHitRow(hit, words, hit == answer.mail.first()) { deeds.open(hit) } }
    if (answer.mail.isEmpty()) item("nothing") {
        BlankState(str(R.string.no_matching_mail), str(R.string.try_other_words_or_check_that), isSmall = true)
        if (model.scope != null) WideButton(str(R.string.search_all_accounts), Modifier.offset(y = (-18).dp).fillMaxWidth(), ButtonKind.Plain) { model.scope = null }
    }
}

/** Something could not be read: why, and another try. */
@Composable
fun FailedLoad(title: String, reason: String, onRetry: () -> Unit) = Column {
    BlankState(title, reason, isSmall = true)
    WideButton(str(R.string.retry), Modifier.offset(y = (-18).dp).fillMaxWidth(), ButtonKind.Plain, onClick = onRetry)
}

// Parts

/** [isFirst]: there is nothing above to keep away from. */
@Composable
private fun SearchHeading(title: String, modifier: Modifier = Modifier, isFirst: Boolean = false, accessory: @Composable () -> Unit = {}) = Row(
    modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = if (isFirst) 10.dp else 24.dp, bottom = 8.dp), Arrangement.SpaceBetween, Alignment.CenterVertically,
) {
    Text(title, Modifier.semantics { heading() }, 13.sp, Semibold, colors.ink2)
    accessory()
}

/** A row with something small at its front: a page, a person, a file, an earlier search. */
@Composable
private fun ResultCell(
    isFirst: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier, hint: String? = null, onLongClick: (() -> Unit)? = null, icon: @Composable () -> Unit,
    trailing: @Composable () -> Unit = {}, words: @Composable () -> Unit,
) = Row(
    modifier.tappable(label = hint, onLongClick = onLongClick, onClick = onClick).lineAbove(isFirst, 62.dp).fillMaxWidth().heightIn(min = 54.dp)
        .padding(horizontal = 20.dp, vertical = 9.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    Box(Modifier.width(30.dp).wrapContentWidth(unbounded = true)) { icon() }
    Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) { words() }
    trailing()
}

@Composable
private fun MailHitRow(hit: MailHit, words: List<String>, isFirst: Boolean, onClick: () -> Unit) = Row(
    Modifier.marked(app.router.isSideBySide && app.router.reading == hit.threadId).tappable(onClick = onClick).lineAbove(isFirst, 74.dp).fillMaxWidth()
        .padding(horizontal = 20.dp, vertical = 11.dp),
    Arrangement.spacedBy(12.dp),
) {
    Avatar(hit.sender.name, hit.sender.email)
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            MarkedText(hit.sender.displayName, words, Modifier.weight(1f), 16.5.sp, Medium)
            Text(DateText.short(hit.date), size = 13.5.sp, color = colors.ink3, lines = 1)
        }
        MarkedText(hit.subject.orNoSubject, words, size = 15.sp)
        MarkedText(hit.snippet, size = 14.5.sp, color = colors.ink3)
        if (hit.place != null) {
            Box(Modifier.padding(top = 3.dp).background(colors.wash, RoundedCornerShape(6.dp)).heightIn(min = 20.dp).padding(horizontal = 7.dp), Alignment.Center) {
                Text(hit.place, size = 12.sp, weight = Medium, color = colors.ink2, lines = 1)
            }
        }
    }
}

/** The kind of a file, as a small coloured sheet of paper. */
@Composable
private fun FileTile(file: FoundAttachment) =
    Box(Modifier.size(32.dp, 38.dp).background(fileTint(file.filename, file.mimeType), RoundedCornerShape(8.dp)), Alignment.Center) {
        Icon(fileIcon(file.filename, file.mimeType), size = 20.dp, tint = Color.White)
    }

/** The line between two rows; the first one has none. */
@Composable
fun Modifier.lineAbove(isFirst: Boolean, inset: Dp, end: Dp = 0.dp): Modifier {
    val color = colors.hairline
    return if (isFirst) this else drawBehind { drawLine(color, Offset(inset.toPx(), 0f), Offset(size.width - end.toPx(), 0f), 0.5.dp.toPx()) }
}
