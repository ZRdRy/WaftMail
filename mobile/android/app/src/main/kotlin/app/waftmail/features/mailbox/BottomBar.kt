package app.waftmail.features.mailbox

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadQuery
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.Composition
import app.waftmail.stores.Route
import app.waftmail.stores.Router
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.stores.continueWriting
import app.waftmail.ui.BarIcon
import app.waftmail.ui.Gap
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Motion
import app.waftmail.ui.OnDeck
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.Unfolding
import app.waftmail.ui.atBottomEdge
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.fadedBottom
import app.waftmail.ui.floating
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text
import app.waftmail.ui.title
import kotlinx.coroutines.launch

/**
 * The bar at the bottom of the mailboxes page and of every list: searching and writing, with room for one
 * more button at the front, and above it a message put aside.
 */
@Composable
fun BottomBar(modifier: Modifier = Modifier, ground: Color = colors.paper, leading: @Composable () -> Unit = {}) {
    Column(modifier.fillMaxWidth().fadedBottom(ground).atBottomEdge().padding(start = 20.dp, end = 20.dp, top = 22.dp)) {
        DockBar()
        OnDeck {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                leading()
                SearchPill()
                ComposeButton()
            }
        }
    }
}

@Composable
private fun RowScope.SearchPill() {
    BoxWithConstraints(Modifier.weight(1f)) {
        val name = when {
            maxWidth >= 150.dp -> str(R.string.search_mail)
            maxWidth >= 104.dp -> str(R.string.search)
            else -> null
        }
        Row(
            Modifier.pressable(scale = 0.97f, label = str(R.string.search_mail), corner = 24.dp) { app.router.push(Route.Search()) }.floating(CircleShape)
                .fillMaxWidth().height(48.dp).padding(horizontal = if (name == null) 0.dp else 16.dp),
            if (name == null) Arrangement.Center else Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
        ) {
            Icon(R.drawable.ic_search, size = 22.dp)
            if (name != null) Text(name, color = colors.ink2, lines = 1)
        }
    }
}

/** Writes a new message; held down, it offers the drafts to go on with. */
@Composable
fun ComposeButton(modifier: Modifier = Modifier) {
    var drafts by remember { mutableStateOf(emptyList<Pair<ThreadSummary, RowDetail>>()) }
    val scope = rememberCoroutineScope()
    fun write() = app.router.compose(Composition.New(from = app.scoped))
    val menu = rememberMenu(290.dp) {
        item(text(R.string.compose_new_message), R.drawable.ic_edit_square) { write() }
        if (drafts.isEmpty()) return@rememberMenu
        line()
        heading(text(R.string.continue_writing))
        for ((thread, detail) in drafts) {
            item(thread.title, R.drawable.ic_description, detail.recipients.firstOrNull()?.let { text(R.string.to, it.displayName) }) {
                detail.draftId?.let(app::continueWriting)
            }
        }
    }
    RoundButton(
        R.drawable.ic_edit_square, str(R.string.compose), modifier.then(menu.anchor), 48.dp, isProminent = true,
        onLongClick = {
            scope.launch {
                drafts = latestDrafts()
                menu.open()
            }
        },
    ) { write() }
}

/** The latest ones that can be written on. */
private suspend fun latestDrafts(): List<Pair<ThreadSummary, RowDetail>> = runCatching {
    app.core.threads(ThreadQuery(folderRole = FolderRole.Drafts, limit = 5)).mapNotNull { thread ->
        val detail = app.core.thread(thread.id)?.let(RowDetail::of)
        if (detail?.draftId != null && detail.canDiscard) thread to detail else null
    }
}.getOrDefault(emptyList())

/** Shows only unread mail; held down, it offers the other choices. */
@Composable
fun FilterButton(store: MailListStore) {
    val menu = rememberMenu(200.dp) { filterChoices(store) }
    RoundButton(R.drawable.ic_filter_list, str(R.string.unread_only), menu.anchor, 48.dp, isOn = store.filter != MailListStore.Filter.All, onLongClick = menu::open) {
        Haptic.tick()
        store.show(if (store.filter == MailListStore.Filter.All) MailListStore.Filter.Unread else MailListStore.Filter.All)
    }
}

/** A message put aside while its writer looks something up, just above the bar. */
@Composable
private fun DockBar() {
    val docked = app.router.docked
    var last by remember { mutableStateOf<List<Router.Docked>>(emptyList()) }
    if (docked.isNotEmpty()) last = docked
    val latest = last.lastOrNull() ?: return
    val menu = rememberMenu(290.dp) {
        for (message in docked.asReversed()) item(message.name, R.drawable.ic_edit_square, message.detail.ifEmpty { null }, onClick = message.resume)
    }
    Unfolding(docked.isNotEmpty()) {
        Column {
            Row(menu.anchor.floating(CircleShape).fillMaxWidth().height(46.dp), verticalAlignment = Alignment.CenterVertically) {
                Row(
                    Modifier.weight(1f).pressable(scale = 0.98f, corner = 23.dp) { if (docked.size > 1) menu.open() else latest.resume() }.height(46.dp).padding(start = 16.dp, end = 4.dp),
                    Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
                ) {
                    Icon(R.drawable.ic_edit_square, size = 20.dp, tint = colors.brand)
                    Text(latest.name, Modifier.weight(1f, false), 15.5.sp, Semibold, lines = 1)
                    Text(latest.detail, size = 14.sp, color = colors.ink2, lines = 1)
                }
                if (last.size > 1) CountBadge(last.size.toString())
                BarIcon(R.drawable.ic_close, str(R.string.collapse), iconSize = 20.dp, tint = colors.ink2, onClick = latest.close)
            }
            Gap(10.dp)
        }
    }
}

private val Router.Docked.name get() = title.ifEmpty { text(R.string.new_message) }

/** A number in a small capsule. */
@Composable
fun CountBadge(text: String, modifier: Modifier = Modifier, color: Color = colors.brand) {
    Box(modifier.background(color, CircleShape).widthIn(min = 21.dp).heightIn(min = 21.dp).padding(horizontal = 6.dp), Alignment.Center) {
        Text(text, size = 12.5.sp, weight = Semibold, color = Color.White, hasEvenDigits = true, lines = 1)
    }
}

/** What can be done with the rows picked. */
@Composable
fun PickBar(page: ListPage, modifier: Modifier = Modifier) {
    val picked = page.store.threads(page.picked)
    val role = page.role
    val shown by animateFloatAsState(if (picked.isEmpty()) 0.35f else 1f, Motion.quick())
    val marks = rememberMenu {
        val anyUnread = picked.any { it.isUnread }
        val anyPlain = picked.any { !it.isStarred }
        item(if (anyUnread) text(R.string.mark_as_read) else text(R.string.mark_as_unread), if (anyUnread) R.drawable.ic_drafts else R.drawable.ic_mail) { page.withPicked { app.mail.setRead(it, anyUnread) } }
        item(if (anyPlain) text(R.string.add_star) else text(R.string.remove_star), if (anyPlain) R.drawable.ic_star else R.drawable.ic_star_fill) { page.withPicked { page.star(it, anyPlain) } }
        if (page.canReport()) item(text(R.string.move_to_spam), R.drawable.ic_gpp_maybe) { page.withPicked(page::spam) }
    }
    Box(modifier.fillMaxWidth().fadedBottom().atBottomEdge().padding(start = 20.dp, end = 20.dp, top = 22.dp), Alignment.Center) {
        Row(Modifier.floating(CircleShape).widthIn(max = 520.dp).height(60.dp).padding(horizontal = 8.dp).alpha(shown), verticalAlignment = Alignment.CenterVertically) {
            @Composable fun choice(title: String, icon: Int, color: Color = colors.ink, modifier: Modifier = Modifier, onClick: () -> Unit) = Column(
                modifier.weight(1f).pressable(picked.isNotEmpty(), 0.92f, onClick = onClick).heightIn(min = 52.dp).padding(top = 7.dp), Arrangement.spacedBy(3.dp), Alignment.CenterHorizontally,
            ) {
                Icon(icon, size = 23.dp, tint = color)
                Text(title, size = 11.sp, color = color, lines = 1)
            }
            if (role == FolderRole.Drafts) return@Row choice(str(R.string.discard), R.drawable.ic_delete, colors.danger) { page.withPicked(page::discard) }
            val archives = if (picked.isEmpty()) role != FolderRole.Archive && role != FolderRole.Spam && role != FolderRole.Trash else picked.any(page::canArchive)
            if (archives) {
                choice(str(R.string.archive_2), R.drawable.ic_archive) { page.withPicked(page::archive) }
            } else {
                choice(str(R.string.move_back), R.drawable.ic_inbox) { page.withPicked(page::putBack) }
            }
            if (role != FolderRole.Spam && role != FolderRole.Trash && role != FolderRole.Sent) choice(str(R.string.later), R.drawable.ic_schedule) { page.present(SheetRoute::Snooze) }
            choice(str(R.string.mark), R.drawable.ic_label, modifier = marks.anchor) { marks.open() }
            choice(str(R.string.move), R.drawable.ic_folder) { page.present(SheetRoute::Move) }
            if (role != FolderRole.Trash) choice(str(R.string.delete), R.drawable.ic_delete, colors.danger) { page.withPicked(page::trash) }
        }
    }
}
