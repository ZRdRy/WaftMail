package app.waftmail.features.settings

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.Medium
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.str

/** The keys that work with a hardware keyboard. */
@Composable
fun ShortcutsPage() = CellPage(str(R.string.shortcuts), beside = { CellGroup(footer = str(R.string.these_work_when_a_keyboard_is)) { Combinations.forEach { ShortcutCell(it) } } }) {
    CellGroup { Letters.forEach { ShortcutCell(it) } }
}

@Composable
private fun ShortcutCell(shortcut: Pair<Int, String>) = Cell(str(shortcut.first), modifier = Modifier.semantics(mergeDescendants = true) {}) {
    Text(shortcut.second, size = 15.sp, weight = Medium, color = colors.ink3, isMono = true, lines = 1)
}

/** While nothing is being typed. */
private val Letters = listOf(
    R.string.next_previous_message to "J / K", R.string.next_previous_page to "Space", R.string.archive_2 to "E", R.string.snooze_2 to "H", R.string.mark_as_unread to "U", R.string.star to "S", R.string.translate to "T",
    R.string.reply_reply_all_forward to "R / A / F", R.string.ai_reply to "G", R.string.delete to "#", R.string.compose_new_message to "C",
)

private val Combinations = listOf(
    R.string.search to "K", R.string.find_in_message to "F", R.string.send to "Enter", R.string.check_mail_now to "Shift N", R.string.move_to_spam to "Shift J",
    R.string.inbox_starred_later_to_dos to "1–4", R.string.settings to ",",
).map { (name, key) -> name to "Ctrl $key" }
