package app.waftmail.features.settings

import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.stores.app
import app.waftmail.ui.Cell
import app.waftmail.ui.CellList
import app.waftmail.ui.Grip
import app.waftmail.ui.Icon
import app.waftmail.ui.MovableRow
import app.waftmail.ui.ProviderIcon
import app.waftmail.ui.Reordering
import app.waftmail.ui.colors
import app.waftmail.ui.rememberReordering
import app.waftmail.ui.str
import app.waftmail.ui.text

/** Puts the mailboxes into the order in which they stand everywhere else. */
@Composable
fun AccountOrderPage() {
    val list = rememberLazyListState()
    val reordering = rememberReordering(list)
    CellList(str(R.string.mailbox_order), list) {
        itemsIndexed(reordering.arranged(app.accounts) { it.id }, { _, account -> account.id }) { at, account -> AccountRow(account, at, reordering) }
        note(text(R.string.drag_a_handle_to_reorder_or))
    }
}

@Composable
private fun LazyItemScope.AccountRow(account: Account, at: Int, reordering: Reordering) {
    val ids = app.accounts.map { it.id }
    fun move(by: Int) = app.arrangeAccounts(ids.toMutableList().apply { add(at + by, removeAt(at)) })
    val up = CustomAccessibilityAction(str(R.string.move_up)) { move(-1).let { true } }
    val down = CustomAccessibilityAction(str(R.string.move_down)) { move(1).let { true } }
    val actions = listOfNotNull(up.takeIf { at > 0 }, down.takeIf { at < ids.lastIndex })
    MovableRow(
        account.id, at == 0, at == ids.lastIndex, reordering, 58.dp,
        hold = reordering.handle(account.id, ids, onMove = app::arrangeAccounts), handle = reordering.handle(account.id, ids, Grip.Touch, app::arrangeAccounts),
    ) {
        Cell(
            app.name(account), account.email, Modifier.semantics(mergeDescendants = true) { customActions = actions },
            icon = { ProviderIcon(account.provider, email = account.email) },
        ) { Icon(R.drawable.ic_drag_handle, size = 24.dp, tint = colors.ink3) }
    }
}
