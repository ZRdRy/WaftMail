package app.waftmail.features.mailbox

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.AuthMethod
import app.waftmail.core.FolderRole
import app.waftmail.stores.AddMailboxStart
import app.waftmail.stores.MailList
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.BarTitle
import app.waftmail.ui.Bold
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellIcon
import app.waftmail.ui.CellValue
import app.waftmail.ui.Grip
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.PageBar
import app.waftmail.ui.ProviderIcon
import app.waftmail.ui.Reordering
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.gliding
import app.waftmail.ui.icon
import app.waftmail.ui.marked
import app.waftmail.ui.plural
import app.waftmail.ui.pluralText
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.rememberMinute
import app.waftmail.ui.rememberReordering
import app.waftmail.ui.scrolled
import app.waftmail.ui.sky
import app.waftmail.ui.str
import app.waftmail.ui.text
import app.waftmail.ui.title
import app.waftmail.ui.underBars

/** The first page: which mailbox is on show, its boxes, and the user's own folders. */
@Composable
fun MailboxesPage() {
    val room = LocalRoom.current
    val scroll = rememberLazyListState()
    val density = LocalDensity.current
    val hasTitle by remember(density) { derivedStateOf { scroll.scrolled() > with(density) { 38.dp.toPx() } } }
    val hasSidebar = app.router.hasSidebar
    Box(Modifier.fillMaxSize().background(colors.group).sky(room.top + 184.dp) { scroll.scrolled() }) {
        LazyColumn(
            Modifier.underBars().fillMaxSize(), scroll,
            PaddingValues(room.left, room.barBottom, room.right, if (hasSidebar) room.rise + 24.dp else room.rise + 48.dp + 24.dp),
        ) {
            if (!room.isShort) item { LargeTitle(str(R.string.mailboxes), Modifier.padding(start = 20.dp, end = 20.dp, top = 2.dp)) }
            item { AccountStrip() }
            item { BoxTiles() }
            item { CellGroup { for (role in listOf(FolderRole.Drafts, FolderRole.Sent, FolderRole.Archive, FolderRole.Spam, FolderRole.Trash)) BoxCell(role) } }
            for (account in app.accounts) if (app.scoped == null || account.id == app.scoped) folderRows(account)
            item { PageTail() }
        }
        // As a column of its own it stands beside a list that has them.
        if (!hasSidebar) BottomBar(Modifier.align(Alignment.BottomCenter), colors.group)
        PageBar(
            { BarTitle(str(R.string.mailboxes), isShown = hasTitle || room.isShort) }, ground = colors.group, sky = colors.skyTop, scrolled = { scroll.scrolled() },
            trailing = { RoundButton(R.drawable.ic_settings, str(R.string.settings)) { app.router.go(Route.Settings(SettingsPage.Root)) } },
        )
    }
}

/** It is the list in the column beside the mailboxes. */
fun isOnShow(route: Route): Boolean = app.router.hasSidebar && app.router.place == route

// The boxes

/** The four places looked at most, with how much is in each. */
@Composable
private fun BoxTiles() {
    val inbox = Route.Mails(MailList.Inbox)
    Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 22.dp), Arrangement.spacedBy(12.dp)) {
        @Composable fun pair(content: @Composable (Modifier) -> Unit) = Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) { content(Modifier.weight(1f)) }
        pair {
            BoxTile(str(R.string.inbox), R.drawable.ic_inbox, Color(0xff2563eb), app.unread(app.scoped), inbox, it)
            BoxTile(str(R.string.word_starred), R.drawable.ic_star_fill, Color(0xffe09b0b), totalOf(MailList(FolderRole.Starred)), Route.Mails(MailList(FolderRole.Starred)), it)
        }
        pair {
            BoxTile(str(R.string.later), R.drawable.ic_schedule, Color(0xff7c5ce0), totalOf(MailList(FolderRole.Snoozed)), Route.Mails(MailList(FolderRole.Snoozed)), it)
            BoxTile(str(R.string.to_dos), R.drawable.ic_checklist, Color(0xff16a34a), app.openTodos, Route.Todos, it)
        }
    }
}

@Composable
private fun BoxTile(title: String, icon: Int, color: Color, count: Int, route: Route, modifier: Modifier) {
    val isOn = isOnShow(route)
    val brand = colors.brand
    Column(
        modifier.pressable(scale = 0.965f, corner = 24.dp) { app.router.go(route) }
            .clearAndSetSemantics {
                contentDescription = if (count > 0) "$title, $count" else title
                if (isOn) selected = true
            }
            .takesMail(BoxPlace.of(route), 24.dp, 0.dp).background(colors.card, RoundedCornerShape(24.dp))
            .drawBehind { if (isOn) ring(brand, 24.dp.toPx(), 2.5.dp.toPx()) }
            .heightIn(min = 94.dp).padding(horizontal = 15.dp, vertical = 13.dp),
        Arrangement.SpaceBetween,
    ) {
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
            Box(Modifier.size(36.dp).background(color, CircleShape), Alignment.Center) { Icon(icon, size = 21.dp, tint = Color.White) }
            if (count > 0) Text(count.toString(), size = 27.sp, weight = Bold, lines = 1)
        }
        Text(title, Modifier.padding(top = 6.dp), 16.sp, Semibold, colors.ink2, lines = 1, autoSize = TextAutoSize.StepBased(11.sp, 16.sp, 0.5.sp))
    }
}

private fun DrawScope.ring(color: Color, corner: Float, line: Float, out: Float = 0f) = drawRoundRect(
    color, Offset(line / 2 - out, line / 2 - out), Size(size.width - line + 2 * out, size.height - line + 2 * out), CornerRadius(corner - line / 2 + out), Stroke(line),
)

@Composable
private fun BoxCell(role: FolderRole) {
    val list = MailList(role)
    // Drafts wait to be written, and new mail in spam may be there by mistake; the rest needs no number.
    val count = when (role) {
        FolderRole.Drafts -> totalOf(list)
        FolderRole.Spam -> unreadOf(list)
        else -> 0
    }
    val route = Route.Mails(list)
    Cell(
        str(role.title), modifier = Modifier.marked(isOnShow(route)).takesMail(BoxPlace.Box(role)), icon = { CellIcon(role.icon) }, onClick = { app.router.go(route) },
        trailing = { CellValue(count.takeIf { it > 0 }?.toString()) },
    )
}

/** How fresh the mail is, and which mailbox needs help. */
@Composable
private fun PageTail() {
    val state = if (app.isOffline) str(R.string.offline_showing_mail_stored_on_this) else syncState(rememberMinute())
    val help = app.accounts.firstOrNull(app::isLockedOut)?.let {
        if (it.authMethod == AuthMethod.Oauth) str(R.string.sign_in_to_again, app.name(it)) else str(R.string.update_the_password_for, app.name(it))
    }
    Text(listOfNotNull(state, help).joinToString(" · "), Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 8.dp), 13.sp, color = colors.ink3, align = TextAlign.Center, isBalanced = true)
}

// The mailboxes

/**
 * The mailboxes side by side: a tap shows only that one everywhere; held, it fetches its mail or opens its
 * settings. Held and moved, one goes to another place.
 */
@Composable
private fun AccountStrip() {
    val list = rememberLazyListState()
    val reordering = rememberReordering(list)
    LazyRow(Modifier.fillMaxWidth(), list, PaddingValues(12.dp, 16.dp, 12.dp, 10.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        item(key = "strip/all") {
            AccountTile(str(R.string.all), app.unread(null), app.scoped == null, onClick = { show(null) }) {
                Box(Modifier.size(54.dp).background(colors.card, TileShape).border(0.5.dp, colors.hairline, TileShape), Alignment.Center) {
                    Icon(R.drawable.ic_stacks, size = 27.dp, tint = colors.brand)
                }
            }
        }
        items(reordering.arranged(app.accounts) { it.id }, { it.id }) { MovableTile(it, reordering) }
        item(key = "strip/add") {
            val add = str(R.string.add_account_2)
            Column(
                Modifier.pressable(scale = 0.94f) { app.router.present(SheetRoute.AddMailbox(AddMailboxStart.Providers)) }.width(72.dp).clearAndSetSemantics { contentDescription = add },
                Arrangement.spacedBy(7.dp), Alignment.CenterHorizontally,
            ) {
                Box(Modifier.size(54.dp).border(1.dp, colors.hairline, TileShape), Alignment.Center) { Icon(R.drawable.ic_add, size = 26.dp, tint = colors.ink3) }
                Text(str(R.string.add), size = 13.sp, color = colors.ink2, lines = 1)
            }
        }
    }
}

private fun show(id: String?) {
    Haptic.tick()
    app.scoped = id
}

@Composable
private fun LazyItemScope.MovableTile(account: Account, reordering: Reordering) {
    val menu = rememberMenu {
        if (app.isLockedOut(account)) {
            item(if (account.authMethod == AuthMethod.Oauth) text(R.string.sign_in_again) else text(R.string.update_password), R.drawable.ic_key) { app.router.present(SheetRoute.FixAccount(account.id)) }
        }
        item(text(R.string.check_mail_now), R.drawable.ic_refresh) { fetch(account) }
        item(text(R.string.account_settings), R.drawable.ic_tune) { app.router.push(Route.Account(account.id)) }
        if (app.accounts.size > 1) item(text(R.string.mailbox_order), R.drawable.ic_swap_vert) { app.router.push(Route.Settings(SettingsPage.AccountOrder)) }
    }
    val isMoving = reordering.isMoving(account.id)
    val rise by animateFloatAsState(if (reordering.isInHand(account.id)) 1f else 0f, Motion.quick())
    Box(gliding(!isMoving).zIndex(if (isMoving) 1f else 0f).then(reordering.handle(account.id, app.accounts.map { it.id }, Grip.HoldAndMove, app::arrangeAccounts))) {
        AccountTile(
            app.name(account), account.unreadCount, app.scoped == account.id,
            menu.anchor.graphicsLayer {
                translationX = reordering.shift(account.id)
                scaleX = 1 + 0.08f * rise
                scaleY = 1 + 0.08f * rise
            },
            app.isLockedOut(account), menu::open, { show(account.id) },
        ) { ProviderIcon(account.provider, email = account.email, size = 54.dp, radius = 19.dp) }
    }
}

private val TileShape = RoundedCornerShape(19.dp)

private fun fetch(account: Account) {
    val name = app.name(account)
    app.attempt {
        val count = app.core.sync(account.id)
        app.reload()
        app.mailChanged()
        app.toasts.show(if (count > 0) pluralText(R.plurals.new_messages, count, name, count) else text(R.string.up_to_date, name), R.drawable.ic_refresh)
    }
}

@Composable
private fun AccountTile(
    name: String, count: Int, isOn: Boolean, modifier: Modifier = Modifier, needsHelp: Boolean = false, onLongClick: (() -> Unit)? = null, onClick: () -> Unit,
    icon: @Composable () -> Unit,
) {
    val brand = colors.brand
    val state = if (needsHelp) str(R.string.password_update_needed) else if (count > 0) plural(R.plurals.unread, count, count) else ""
    Column(
        modifier.pressable(scale = 0.94f, onLongClick = onLongClick, onClick = onClick).width(72.dp).clearAndSetSemantics {
            contentDescription = if (state.isEmpty()) name else "$name, $state"
            if (isOn) selected = true
        },
        Arrangement.spacedBy(7.dp), Alignment.CenterHorizontally,
    ) {
        Box {
            Box(Modifier.drawBehind { if (isOn) ring(brand, 19.dp.toPx(), 2.5.dp.toPx(), 2.5.dp.toPx()) }) { icon() }
            if (needsHelp || count > 0) {
                Box(Modifier.align(Alignment.TopEnd).offset(8.dp, (-8).dp).background(colors.group, CircleShape).padding(2.5.dp)) {
                    CountBadge(if (needsHelp) "!" else count.toString(), color = if (needsHelp) colors.amber else brand)
                }
            }
        }
        Text(name, size = 13.sp, weight = if (isOn) Semibold else FontWeight.Normal, color = if (isOn) colors.ink else colors.ink2, lines = 1)
    }
}
