package app.waftmail.features.mailbox

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.snap
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.LifecycleResumeEffect
import app.waftmail.R
import app.waftmail.core.FolderRole
import app.waftmail.stores.AppModel
import app.waftmail.stores.MailList
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.BackButton
import app.waftmail.ui.BarIcon
import app.waftmail.ui.BarTitle
import app.waftmail.ui.BlankState
import app.waftmail.ui.ButtonGroup
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.OnBack
import app.waftmail.ui.PageBar
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.empty
import app.waftmail.ui.feels
import app.waftmail.ui.floating
import app.waftmail.ui.plural
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.rememberMinute
import app.waftmail.ui.sky
import app.waftmail.ui.str
import app.waftmail.ui.swipesRows
import app.waftmail.ui.text
import app.waftmail.ui.underBars
import kotlinx.coroutines.delay

/** A list of conversations: the inbox, every other box, and the user's own folders. */
@Composable
fun MailListPage(list: MailList) {
    val page = remember(list) { app.router.memory(Route.Mails(list)) { ListPage(list) } }
    val density = LocalDensity.current
    val room = LocalRoom.current
    SideEffect {
        page.pull.density = density
        page.width = room.width
    }
    LaunchedEffect(page) { page.pull.toTop = { if (page.scrolled > 0) page.scroll.animateScrollToItem(0) } }
    Updates(page)
    OnBack(page.isPicking) { page.stopPicking() }
    // Without the large title the mail begins that much further up.
    val sky = (if (page.role == FolderRole.Inbox) 276.dp else 202.dp) + room.top - 24.dp - if (room.isShort) 76.dp else 0.dp
    Box(Modifier.fillMaxSize().background(colors.paper).sky(sky) { page.scrolled }) {
        PullEnvelope(page.pull, Modifier.padding(top = room.top))
        Rows(page)
        Box(Modifier.align(Alignment.BottomCenter)) {
            Swapping(page.isPicking) { isPicking -> if (isPicking) PickBar(page) else BottomBar { FilterButton(page.store) } }
        }
        TopBar(page)
    }
}

/** One thing takes the place of another where both stand, without a movement. */
@Composable
private fun Swapping(isOther: Boolean, content: @Composable (Boolean) -> Unit) =
    AnimatedContent(isOther, transitionSpec = { fadeIn(Motion.quick()) togetherWith fadeOut(Motion.quick()) }, contentAlignment = Alignment.BottomCenter) { content(it) }

/** Tells the page what changed elsewhere, without working it out again itself. */
@Composable
private fun Updates(page: ListPage) {
    val store = page.store
    LaunchedEffect(page, app.mailRevision, app.scoped) { page.update() }
    LaunchedEffect(page, app.folders) {
        // A folder that is gone has no list.
        val id = store.list.folderId
        if (id != null && app.phase == AppModel.Phase.Ready && app.folder(id) == null) app.router.close(Route.Mails(store.list))
        store.redraw(app.folders)
    }
    val now = rememberMinute()
    LaunchedEffect(page, now) { store.redraw() }
    LifecycleResumeEffect(page) {
        store.redraw()
        onPauseOrDispose { page.swiping.close() }
    }
    val reading = app.router.reading
    LaunchedEffect(page, reading) { if (reading != null) page.follow(reading) }
    LaunchedEffect(page, store.restarts) { if (store.restarts != page.seenRestarts) page.scroll.scrollToItem(0); page.seenRestarts = store.restarts }
    LaunchedEffect(page, store.reveals) {
        if (store.reveals == page.seenReveals) return@LaunchedEffect
        page.seenReveals = store.reveals
        page.reveal.put(0f)
        page.reveal.go(1f, spec = Motion.quick())
    }
}

// The list

@Composable
private fun Rows(page: ListPage) {
    val room = LocalRoom.current
    val store = page.store
    val lines = store.lines
    val look = RowLook(app.settings.listDensity == "list", app.prefs.previewLines)
    LazyColumn(
        Modifier.underBars().fillMaxSize().swipesRows(page.swiping, page.scroll) { !page.isPicking && page.pull.pulled <= 0f }.dragsRows(page)
            .feels(page.pull.finger).nestedScroll(page.pull).graphicsLayer { translationY = page.pull.pulled },
        page.scroll, PaddingValues(room.left, room.barBottom, room.right, room.rise + 48.dp + 24.dp),
    ) {
        item("top", "top") { ListHeader(page) }
        items(lines.all, { it.id }, ListLine::kind) { line ->
            val gliding = gliding(lines.glides).then(if (page.reveal.isMoving) Modifier.revealing(page) else Modifier)
            when (line) {
                is ListLine.Heading -> DayHeading(line.title, gliding)
                is ListLine.Mail -> {
                    LaunchedEffect(line.id, store.hasMore) { store.appeared(line.id) }
                    MailRow(line, page, look, gliding)
                }
            }
        }
        item("end", "end") { ListEnd(store) }
    }
}

/** Rows that need other parts are made anew instead of being changed into each other. */
private val ListLine.kind get() = if (this is ListLine.Mail) if (row.chips.isEmpty()) "mail" else "chips" else "day"

/**
 * When mail goes or comes the others glide; other mail altogether is simply there. The list has to follow
 * its rows all the time: from one it did not know, it would not know where it comes from.
 */
@Composable
private fun LazyItemScope.gliding(glides: Boolean): Modifier =
    if (glides) Modifier.animateItem(Motion.quick(), Motion.standard(), Motion.quick()) else Modifier.animateItem(null, snap(), null)

/** New contents rise into place after the filter or the category changed. */
private fun Modifier.revealing(page: ListPage) = graphicsLayer {
    alpha = page.reveal.value
    translationY = 8.dp.toPx() * (1 - page.reveal.value)
}

/** What stands below the last row: more to come, nothing at all, or what went wrong. */
@Composable
private fun ListEnd(store: MailListStore) {
    val phase = store.phase
    when {
        // Reading takes a moment at most; only a longer one is worth a sign.
        phase == MailListStore.Phase.Loading -> {
            var isSlow by remember { mutableStateOf(false) }
            LaunchedEffect(Unit) {
                delay(500)
                isSlow = true
            }
            Box(Modifier.fillMaxWidth().height(160.dp), Alignment.Center) { if (isSlow) Spinner() }
        }
        phase is MailListStore.Phase.Failed -> BlankState(str(R.string.couldnt_load_mail), phase.reason) {
            WideButton(str(R.string.retry), Modifier, ButtonKind.Soft) { store.restart() }
        }
        store.lines.all.isEmpty() && store.isFiltered ->
            BlankState(str(R.string.no_mail_here), if (store.filter == MailListStore.Filter.Unread) str(R.string.youve_read_everything) else str(R.string.try_another_category))
        store.lines.all.isEmpty() -> store.list.role.empty.let { (title, detail) -> BlankState(str(title), detail?.let { str(it) }) }
        store.hasMore -> Box(Modifier.fillMaxWidth().heightIn(min = 64.dp), Alignment.Center) {
            LaunchedEffect(store.lines) { store.loadMore() }
            Spinner()
        }
    }
}

// The bar at the top

@Composable
private fun TopBar(page: ListPage) {
    val under = with(LocalDensity.current) { 38.dp.toPx() }
    val hasTitle by remember(page, under) { derivedStateOf { page.scrolled > under } }
    val isShort = LocalRoom.current.isShort
    val sky = colors.skyTop
    if (page.isPicking) {
        val count = page.picked.size
        PageBar(
            { BarTitle(if (count > 0) plural(R.plurals.selected, count, count) else str(R.string.select_messages)) }, sky = sky, scrolled = { page.scrolled },
            leading = {
                Box(
                    Modifier.pressable(corner = 22.dp) { page.pickAll() }.floating(CircleShape).height(44.dp).padding(horizontal = 16.dp), Alignment.Center,
                ) { Text(if (page.isAllPicked) str(R.string.deselect_all) else str(R.string.select_all), size = 16.sp, lines = 1) }
            },
            trailing = { RoundButton(R.drawable.ic_check, str(R.string.done), isProminent = true) { page.stopPicking() } },
        )
    } else {
        PageBar(
            { BarTitle(page.store.list.name, detail(page), hasTitle || isShort) }, sky = sky, scrolled = { page.scrolled },
            leading = { BackButton() },
            trailing = { ListButtons(page) },
        )
    }
}

/** What the large title said besides the name, once that has scrolled away. */
@Composable
private fun detail(page: ListPage): String {
    when (page.store.filter) {
        MailListStore.Filter.Unread -> return str(R.string.unread_only)
        MailListStore.Filter.Attachments -> return str(R.string.attachments_only)
        MailListStore.Filter.All -> {}
    }
    val account = page.store.folder?.let { app.account(it.accountId) } ?: app.account(app.scoped)
    val owner = account?.let(app::name) ?: str(R.string.all_accounts)
    return if (page.role == FolderRole.Inbox) "$owner · ${countText(page.store.list)}" else owner
}

@Composable
private fun ListButtons(page: ListPage) {
    val menu = rememberMenu {
        // Compact rows have no pictures to tap.
        item(text(R.string.select_messages), R.drawable.ic_check_circle) { page.startPicking() }
        if (page.role != FolderRole.Drafts && !page.store.isFiltered) {
            item(text(R.string.mark_all_as_read), R.drawable.ic_drafts, isEnabled = unreadOf(page.store.list) > 0) { app.mail.markAllRead(page.store.list) }
        }
        item(text(R.string.check_mail_now), R.drawable.ic_refresh) { page.pull.startFromMenu() }
        line()
        for ((density, title, icon) in listOf(Triple("card", text(R.string.comfortable), R.drawable.ic_list_alt), Triple("list", text(R.string.compact), R.drawable.ic_view_agenda))) {
            item(title, icon, isChecked = app.settings.listDensity == density) { app.updateSettings { it.copy(listDensity = density) } }
        }
    }
    ButtonGroup {
        if (page.role == FolderRole.Inbox) BarIcon(R.drawable.ic_stacks, str(R.string.focus)) { app.router.present(SheetRoute.Flow) }
        BarIcon(R.drawable.ic_more_horiz, str(R.string.more), menu.anchor) { menu.open() }
    }
}
