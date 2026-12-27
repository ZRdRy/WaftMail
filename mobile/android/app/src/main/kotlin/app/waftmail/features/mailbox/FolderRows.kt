package app.waftmail.features.mailbox

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.Folder
import app.waftmail.core.FolderRole
import app.waftmail.core.ProviderKind
import app.waftmail.stores.MailList
import app.waftmail.stores.MoveTargets
import app.waftmail.stores.Question
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Cell
import app.waftmail.ui.CellIcon
import app.waftmail.ui.CellValue
import app.waftmail.ui.Gap
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.MenuBuilder
import app.waftmail.ui.Motion
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.cardRow
import app.waftmail.ui.colors
import app.waftmail.ui.cssColor
import app.waftmail.ui.listed
import app.waftmail.ui.marked
import app.waftmail.ui.plural
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text

/** Shows the labels that are kept out of the lists, to look into or to bring back; by mailbox. */
private var showsHidden by mutableStateOf(emptySet<String>())

/** The user's own folders in one mailbox, under a heading that folds them away. */
fun LazyListScope.folderRows(account: Account) {
    val own = app.folders.filter { it.accountId == account.id && it.role == FolderRole.Label.id }
    val hidden = own.filter { it.isHidden }
    val isFolded = account.id in app.prefs.foldedMailboxes
    if (own.isEmpty()) {
        // The first one of a mailbox, where it is clear which mailbox that is.
        if (!account.canHaveFolders || account.lastSyncedAt == null || app.scoped != account.id && app.accounts.size != 1) return
        return item("new:${account.id}") {
            Box(Modifier.cardRow(isFirst = true, isLast = true)) { Cell(str(R.string.new_folder), icon = { CellIcon(R.drawable.ic_create_new_folder) }, onClick = { create(account) }) }
            Gap(22.dp)
        }
    }
    item("folders:${account.id}") { Heading(account, isFolded) }
    if (!isFolded) {
        val rows = own.filter { !it.isHidden } + if (account.id in showsHidden) hidden else emptyList()
        items(rows, { it.id }, { "folder" }) { folder ->
            Box(Modifier.animateItem(Motion.quick(), Motion.standard(), Motion.quick()).cardRow(folder === rows.first(), folder === rows.last())) { FolderRow(folder, account) }
        }
        if (hidden.isNotEmpty()) item("hidden:${account.id}") { HiddenNote(account, hidden) }
    }
    item("gap:${account.id}") { Gap(22.dp) }
}

private fun fold(account: Account, folds: Boolean) {
    app.prefs.foldedMailboxes = if (folds) app.prefs.foldedMailboxes + account.id else app.prefs.foldedMailboxes - account.id
}

private fun create(account: Account) {
    // The new one is to be seen when the sheet has closed.
    fold(account, false)
    app.router.present(SheetRoute.NewFolder(account.id))
}

@Composable
private fun Heading(account: Account, isFolded: Boolean) {
    val turned by animateFloatAsState(if (isFolded) -90f else 0f, Motion.quick())
    val state = if (isFolded) str(R.string.collapsed) else str(R.string.expanded)
    Row(Modifier.fillMaxWidth().padding(start = 32.dp, end = 26.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).pressable(scale = 0.98f) {
                Haptic.tick()
                fold(account, !isFolded)
            }.semantics {
                heading()
                stateDescription = state
            }.padding(vertical = 8.dp),
            Arrangement.spacedBy(3.dp), Alignment.CenterVertically,
        ) {
            Text(str(R.string.folders_in, app.name(account)), Modifier.weight(1f, false), 13.sp, Semibold, colors.ink2, lines = 1)
            Icon(R.drawable.ic_keyboard_arrow_down, Modifier.rotate(turned), 17.dp, colors.ink2)
        }
        if (account.canHaveFolders) TextButton(str(R.string.text_new), label = str(R.string.new_folder)) { create(account) }
    }
}

@Composable
private fun FolderRow(folder: Folder, account: Account) {
    val route = Route.Mails(MailList(FolderRole.Label, folder.id))
    val menu = rememberMenu { folderMenu(folder) }
    Cell(
        // With the folders it is inside of, as far as the server says.
        MoveTargets.segments(folder, account.capabilities.labels && !folder.isSystem).joinToString(" › "),
        modifier = menu.anchor.marked(isOnShow(route)).takesMail(BoxPlace.Own(folder)).alpha(if (folder.isHidden) 0.55f else 1f),
        icon = { FolderDot(folder.color) }, onLongClick = menu::open, onClick = { app.router.go(route) },
        trailing = { CellValue(folder.totalCount.takeIf { it > 0 }?.toString()) },
    )
}

/** The colour of a folder, where other cells have their symbol. */
@Composable
fun FolderDot(color: String?) =
    Box(Modifier.width(30.dp), Alignment.Center) { Box(Modifier.size(12.dp).background(cssColor(color) ?: colors.brand, CircleShape)) }

/** Says that there are labels which are not in the list, and shows them for a while. */
@Composable
private fun HiddenNote(account: Account, hidden: List<Folder>) {
    val isOpen = account.id in showsHidden
    Row(Modifier.padding(start = 32.dp, end = 26.dp, top = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(
            if (isOpen) str(R.string.showing_system_labels, hidden.map { it.name }.listed) else plural(R.plurals.system_labels_hidden, hidden.size, hidden.size), Modifier.weight(1f, false), 13.sp, color = colors.ink3,
        )
        TextButton(if (isOpen) str(R.string.collapse) else str(R.string.show), size = 13f) { showsHidden = if (isOpen) showsHidden - account.id else showsHidden + account.id }
    }
}

/** The colours a folder can have. */
enum class FolderColor(val css: String, val title: Int) {
    Sky("#0088FF", R.string.sky_blue),
    Grass("#16A34A", R.string.grass_green),
    Orange("#F59E0B", R.string.orange),
    Purple("#8E4EC6", R.string.purple),
    Red("#E5484D", R.string.red),
    Lake("#0D9488", R.string.teal),
}

/** Its server keeps folders that can be made, renamed and deleted. */
val Account.canHaveFolders get() = provider != ProviderKind.Demo && serverConfig.pop3 == null

/** The user made it, on a server that lets it be renamed and deleted. */
fun Folder.isEditable(account: Account?) = !isSystem && account?.canHaveFolders == true

/** What can be done with a folder. A label of the service itself can only be hidden and coloured. */
private fun MenuBuilder.folderMenu(folder: Folder) {
    val account = app.account(folder.accountId)
    val isEditable = folder.isEditable(account)
    if (isEditable) item(text(R.string.rename), R.drawable.ic_edit) { app.router.present(SheetRoute.EditFolder(folder)) }
    more(text(R.string.color), R.drawable.ic_palette) {
        for (color in FolderColor.entries) {
            item(text(color.title), dot = cssColor(color.css), isChecked = folder.color.equals(color.css, ignoreCase = true)) {
                app.attempt {
                    app.core.updateFolder(folder.id, color.css)
                    app.reload()
                }
            }
        }
    }
    if (folder.isSystem) {
        item(if (folder.isHidden) text(R.string.show_in_list) else text(R.string.hide_from_list), if (folder.isHidden) R.drawable.ic_visibility else R.drawable.ic_visibility_off) { hide(folder, !folder.isHidden) }
    }
    if (!isEditable) return
    line()
    item(text(R.string.delete_folder), R.drawable.ic_delete, isDestructive = true) { askToDelete(folder, account?.capabilities?.labels == true) }
}

private fun hide(folder: Folder, hidden: Boolean) {
    app.attempt {
        app.core.setFolderHidden(folder.id, hidden)
        app.reload()
        if (hidden) app.toasts.show(text(R.string.hidden, folder.name), R.drawable.ic_visibility_off) { hide(folder, false) }
    }
}

private fun askToDelete(folder: Folder, isLabel: Boolean) = app.toasts.ask(
    Question(
        text(R.string.delete_2, folder.name),
        if (isLabel) text(R.string.the_label_is_removed_from_your) else text(R.string.the_folder_will_be_deleted_on),
        if (isLabel) text(R.string.delete_label) else text(R.string.delete_folder), isDestructive = true,
    ) {
        app.attempt {
            app.core.deleteFolder(folder.id)
            app.reload()
            app.mailChanged()
        }
    },
)
