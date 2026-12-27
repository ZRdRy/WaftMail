package app.waftmail.features.mailbox

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.MoveOption
import app.waftmail.stores.MoveTargets
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.BlankState
import app.waftmail.ui.Cell
import app.waftmail.ui.CellIcon
import app.waftmail.ui.CellValue
import app.waftmail.ui.Gap
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Mark
import app.waftmail.ui.RoundButton
import app.waftmail.ui.SearchField
import app.waftmail.ui.Semibold
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.aboveKeyboard
import app.waftmail.ui.cardRow
import app.waftmail.ui.colors
import app.waftmail.ui.icon
import app.waftmail.ui.plural
import app.waftmail.ui.str
import app.waftmail.ui.text
import app.waftmail.ui.title
import java.text.Normalizer

/** Asks where conversations should go: the boxes, the folders used last, and all the others. */
@Composable
fun MoveSheet(threads: List<ThreadSummary>) {
    val sheet = LocalSheet.current
    val query = rememberTextFieldState()
    var choices by remember { mutableStateOf<MoveChoices?>(null) }
    LaunchedEffect(Unit) { choices = MoveChoices.of(threads) }
    val targets = choices
    fun choose(choice: MoveChoice) {
        sheet?.close()
        if (!choice.isHere) choice.move(threads)
    }
    // Where a new folder would be: mail of several mailboxes has no folder in common that could be made.
    val mailbox = threads.map { it.accountId }.distinct().singleOrNull()?.let(app::account)?.takeIf(Account::canHaveFolders)
    Column(Modifier.fillMaxSize()) {
        SheetHeader(if (threads.size > 1) plural(R.plurals.move_messages, threads.size, threads.size) else str(R.string.move_to_2)) {
            if (mailbox != null) RoundButton(R.drawable.ic_create_new_folder, str(R.string.new_folder)) {
                // What was looked for in vain is what the new one is to be called.
                val wanted = query.text.toString().trim()
                app.router.present(SheetRoute.NewFolder(mailbox.id, if (targets?.matches(wanted)?.isEmpty() == true) wanted else "", threads))
            }
        }
        if (targets == null) return@Column
        val wanted = query.text.toString().trim()
        if (targets.needsSearch) {
            SearchField(query, str(R.string.find_folder), Modifier.padding(start = 16.dp, end = 16.dp, bottom = 14.dp)) { targets.matches(wanted).firstOrNull()?.let(::choose) }
        }
        LazyColumn(Modifier.fillMaxSize().aboveKeyboard(), contentPadding = PaddingValues(top = 4.dp, bottom = 18.dp)) {
            if (wanted.isNotEmpty()) {
                val found = targets.matches(wanted)
                if (found.isEmpty()) item { BlankState(str(R.string.no_matching_folders), isSmall = true) } else rows(found, ::choose)
                return@LazyColumn
            }
            rows(targets.places, ::choose)
            if (targets.recent.isNotEmpty()) {
                item { Heading(str(R.string.recent)) }
                rows(targets.recent, ::choose)
            }
            if (targets.folders.isNotEmpty()) {
                item { Heading(targets.owner?.let { str(R.string.folders_in, it) } ?: str(R.string.folders_in_all_these_mailboxes)) }
                rows(targets.folders, ::choose)
            }
        }
    }
}

@Composable
private fun Heading(title: String) =
    Text(title, Modifier.fillMaxWidth().padding(start = 32.dp, end = 32.dp, bottom = 7.dp).semantics { heading() }, 13.sp, Semibold, colors.ink2, lines = 1)

private fun LazyListScope.rows(choices: List<MoveChoice>, choose: (MoveChoice) -> Unit) {
    items(choices, { it.id }) { choice ->
        Box(Modifier.cardRow(choice === choices.first(), choice === choices.last())) {
            Cell(
                choice.name, modifier = Modifier.semantics { if (choice.isHere) selected = true }, icon = { if (choice.color == null) CellIcon(choice.icon) else FolderDot(choice.color) },
                onClick = { choose(choice) }, trailing = { CellValue(mark = if (choice.isHere) Mark.Tick else Mark.None) },
            )
        }
    }
    item { Gap(22.dp) }
}

/** A place in the list of the sheet. */
class MoveChoice(
    val id: String, val name: String, val icon: Int = R.drawable.ic_folder,
    /** A folder's colour; the boxes have a symbol instead. */
    val color: String? = null,
    /** The folder of each mailbox the conversations come from. */
    val folderIds: Set<String> = emptySet(),
    /** They are all there already. */
    val isHere: Boolean = false, val move: (List<ThreadSummary>) -> Unit,
)

/** The places conversations can go, in the order the sheet lists them. */
class MoveChoices(
    val places: List<MoveChoice>, val recent: List<MoveChoice>, val folders: List<MoveChoice>,
    /** The mailbox of the folders, when it is one. */
    val owner: String?,
) {
    val needsSearch get() = recent.size + folders.size > FEW

    /** Those whose name fits what was typed, the best first. */
    fun matches(query: String): List<MoveChoice> =
        (recent + folders + places).mapNotNull { choice -> score(choice.name, query)?.let { choice to it } }.sortedBy { it.second }.map { it.first }

    companion object {
        /** Few folders are found at a glance. */
        private const val FEW = 8
        private const val RECENT = 5

        suspend fun of(threads: List<ThreadSummary>): MoveChoices {
            val mail = app.mail
            fun box(role: FolderRole, isHere: Boolean, move: (List<ThreadSummary>) -> Unit) = MoveChoice(role.id, text(role.title), role.icon, isHere = isHere, move = move)
            val places = listOf(
                box(FolderRole.Inbox, threads.all { it.isInInbox }) { mail.move(it, MoveOption("inbox", "", destination = MoveOption.Destination.Inbox)) },
                box(FolderRole.Archive, threads.all { it.isArchived && !it.isTrash && !it.isSpam && it.snoozeUntil == null }) {
                    mail.move(it, MoveOption("archive", "", destination = MoveOption.Destination.Archive))
                },
                box(FolderRole.Spam, threads.all { it.isSpam }) { mail.spam(it) },
                box(FolderRole.Trash, threads.all { it.isTrash }) { mail.trash(it) },
            )
            val hidden = app.folders.filter { it.isHidden }.mapTo(HashSet()) { it.id }
            var movable = MoveTargets.options(threads, app.folders, app.accounts).mapNotNull { option ->
                val ids = (option.destination as? MoveOption.Destination.Folder)?.ids?.values?.toSet() ?: return@mapNotNull null
                if (hidden.containsAll(ids)) null else MoveChoice(option.id, option.name, color = option.color.orEmpty(), folderIds = ids) { mail.move(it, option) }
            }
            // The folder they are in is listed too, so the user sees where they are.
            val here = threads.map { it.folderId }.distinct().singleOrNull()?.let(app::folder)
            if (here != null && here.role == FolderRole.Label.id && !here.isHidden) {
                val order = app.folders.withIndex().associate { (at, folder) -> "folder:${folder.id}" to at }
                movable = (movable + MoveChoice("folder:${here.id}", here.name, color = here.color.orEmpty(), isHere = true) {}).sortedBy { order[it.id] ?: 0 }
            }
            val owner = threads.map { it.accountId }.distinct().singleOrNull()?.let(app::account)?.let(app::name)
            if (movable.size <= FEW) return MoveChoices(places, emptyList(), movable, owner)
            val recent = mail.recentTargets().mapNotNull { id -> movable.firstOrNull { id in it.folderIds } }.distinct().take(RECENT)
            return MoveChoices(places, recent, movable - recent.toSet(), owner)
        }

        /**
         * Lower is better: the start of the name, the start of a word in it, anywhere in it, its letters in
         * this order; `null` when it does not fit.
         */
        fun score(name: String, query: String): Int? {
            val own = plain(name)
            val wanted = plain(query)
            val at = own.indexOf(wanted)
            if (at == 0) return 0
            if (at > 0) return if (own[at - 1].isLetter()) 2 else 1
            var from = 0
            for (letter in wanted) from = own.indexOf(letter, from).also { if (it < 0) return null } + 1
            return 3
        }

        /** Without what distinguishes capitals, accents and wide letters. */
        private fun plain(text: String) = Normalizer.normalize(text, Normalizer.Form.NFKD).replace(Marks, "").lowercase()
        private val Marks = Regex("\\p{Mn}+")
    }
}
