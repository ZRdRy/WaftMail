package app.waftmail.features.mailbox

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.FolderRole
import app.waftmail.stores.AddMailboxStart
import app.waftmail.stores.MailList
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Bold
import app.waftmail.ui.FirstThatFits
import app.waftmail.ui.Gap
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.MailCategory
import app.waftmail.ui.Medium
import app.waftmail.ui.MenuBuilder
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.Unfolding
import app.waftmail.ui.colors
import app.waftmail.ui.pluralText
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.rememberMinute
import app.waftmail.ui.str
import app.waftmail.ui.text
import app.waftmail.ui.title

/**
 * The top of a list: its large title, the line that says what is on show, the categories, and a word of
 * warning when mail cannot come. On a low window the bar at the top has the title instead.
 */
@Composable
fun ListHeader(page: ListPage) {
    val list = page.store.list
    Column(Modifier.fillMaxWidth()) {
        if (!LocalRoom.current.isShort) {
            Box(Modifier.padding(start = 20.dp, end = 20.dp, top = 2.dp).heightIn(min = 42.dp), Alignment.CenterStart) { LargeTitle(list.name) }
        }
        ListStatusLine(page, Modifier.padding(start = 20.dp, end = 20.dp, top = 3.dp))
        if (page.role == FolderRole.Inbox) CategoryStrip(page.store) else Gap(12.dp)
        ListNotices(page.pull)
    }
}

@Composable
fun LargeTitle(title: String, modifier: Modifier = Modifier) = Text(
    title, modifier.semantics { heading() }, 34.sp, Bold, tracking = (-0.2).sp, lines = 1, autoSize = TextAutoSize.StepBased(20.sp, 34.sp, 1.sp),
)

/** The name of a list: of the box, or of the user's folder. */
val MailList.name: String get() = app.folder(folderId)?.name ?: text(role.title)

// The line under the title

/**
 * "All mailboxes · 6 unread · just updated". Where that is too long, when it was updated does not matter that
 * much; while mail is on its way, the count does not.
 */
@Composable
private fun ListStatusLine(page: ListPage, modifier: Modifier) {
    val hasNews = page.pull.phase != PullToFetch.Phase.Idle || page.pull.outcome != null
    val hasState = hasNews || page.role == FolderRole.Inbox
    FirstThatFits(
        { StatusLine(page, true, hasState) }, { StatusLine(page, true, hasState, 13.sp) }, { StatusLine(page, !hasNews, hasNews) },
        modifier = modifier.heightIn(min = 22.dp),
    )
}

@Composable
private fun StatusLine(page: ListPage, hasCount: Boolean, hasState: Boolean, size: TextUnit = 14.5.sp) =
    Row(Modifier, Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
        if (page.store.list.folderId == null) {
            MailboxMenu(Modifier.weight(1f, false), size)
        } else {
            // The one mailbox a label belongs to.
            Text(app.account(page.store.folder?.accountId)?.let(app::name).orEmpty(), Modifier.weight(1f, false), size, Medium, lines = 1)
        }
        if (hasCount) {
            Dot()
            Count(page, size)
        }
        if (hasState) {
            Dot()
            Text(syncState(rememberMinute(), page.pull), size = size, color = colors.ink3, hasEvenDigits = true, lines = 1)
        }
    }

@Composable
private fun Dot() = Text("·", Modifier.semantics { hideFromAccessibility() }, 14.5.sp, color = colors.ink3)

@Composable
private fun Count(page: ListPage, size: TextUnit) {
    val store = page.store
    if (store.filter == MailListStore.Filter.All) return Text(countText(store.list), size = size, color = colors.ink2, lines = 1)
    val menu = rememberMenu { filterChoices(store) }
    Text(
        if (store.filter == MailListStore.Filter.Unread) str(R.string.unread_only) else str(R.string.attachments_only), menu.anchor.pressable { menu.open() }, size, Semibold,
        colors.brandText, lines = 1,
    )
}

/** How much mail a list has, as its header says it. */
fun countText(list: MailList): String {
    if (list.role != FolderRole.Inbox) return text(R.string.text_2, totalOf(list))
    val unread = app.unread(app.scoped)
    return if (unread > 0) pluralText(R.plurals.unread, unread, unread) else text(R.string.no_unread_mail_2)
}

private fun foldersOf(list: MailList) = if (list.folderId != null) listOfNotNull(app.folder(list.folderId)) else app.foldersOf(list.role)

fun totalOf(list: MailList): Int = foldersOf(list).sumOf { it.totalCount }
fun unreadOf(list: MailList): Int = foldersOf(list).sumOf { it.unreadCount }

/** The name of the mailbox on show; a tap offers the others. */
@Composable
private fun MailboxMenu(modifier: Modifier, size: TextUnit) {
    val menu = rememberMenu(290.dp) {
        fun choice(id: String?, title: String, detail: String?) = item(title, detail = detail, isChecked = app.scoped == id) {
            Haptic.tick()
            app.scoped = id
        }
        choice(null, text(R.string.all_accounts), null)
        for (account in app.accounts) choice(account.id, app.name(account), if (app.isLockedOut(account)) text(R.string.password_update_needed) else account.email)
        line()
        item(text(R.string.add_account), R.drawable.ic_add) { app.router.present(SheetRoute.AddMailbox(AddMailboxStart.Providers)) }
    }
    val name = app.account(app.scoped)?.let(app::name) ?: str(R.string.all_accounts)
    val label = str(R.string.mailboxes)
    Row(
        modifier.then(menu.anchor).pressable { menu.open() }.clearAndSetSemantics { contentDescription = "$label, $name" }, Arrangement.spacedBy(2.dp), Alignment.CenterVertically,
    ) {
        Text(name, Modifier.weight(1f, false), size, Medium, lines = 1, overflow = TextOverflow.MiddleEllipsis)
        Icon(R.drawable.ic_keyboard_arrow_down, size = 17.dp, tint = colors.ink2)
    }
}

/** All mail, unread mail, mail with files. */
fun MenuBuilder.filterChoices(store: MailListStore) {
    for ((filter, title) in listOf(MailListStore.Filter.All to text(R.string.all), MailListStore.Filter.Unread to text(R.string.word_unread), MailListStore.Filter.Attachments to text(R.string.attachments))) {
        item(title, isChecked = store.filter == filter) {
            Haptic.tick()
            store.show(filter)
        }
    }
}

// The categories

/** The kinds of mail in the inbox. Without the model that sorts mail there are none, and no strip. */
@Composable
private fun CategoryStrip(store: MailListStore) {
    val counts = app.triage
    // Those with mail, and the one that is on even when its last mail has just gone.
    val shown = MailCategory.entries.map { it to if (it == MailCategory.Reply) counts.reply else counts.categories[it.id] ?: 0 }
        .filter { (category, count) -> count > 0 || category.id == store.category }
    var last by remember { mutableStateOf(shown) }
    if (shown.isNotEmpty()) last = shown
    Unfolding(shown.isNotEmpty(), closed = 12.dp) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, top = 14.dp, bottom = 6.dp), Arrangement.spacedBy(8.dp)) {
            CategoryChip(store, null, str(R.string.all), 0)
            for ((category, count) in last) key(category) { CategoryChip(store, category.id, str(category.title), count) }
        }
    }
}

@Composable
private fun CategoryChip(store: MailListStore, id: String?, name: String, count: Int) {
    val isOn = store.category == id
    val place = remember { BringIntoViewRequester() }
    LaunchedEffect(isOn) { if (isOn) place.bringIntoView() }
    Row(
        Modifier.bringIntoViewRequester(place).pressable(corner = 18.dp) {
            Haptic.tick()
            store.show(if (isOn) null else id)
        }.semantics { if (isOn) selected = true }
            .background(if (isOn) colors.brand else colors.card.copy(alpha = 0.74f), CircleShape)
            .then(if (isOn) Modifier else Modifier.border(0.5.dp, colors.hairline, CircleShape))
            .height(36.dp).padding(horizontal = 14.dp),
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        Text(name, size = 15.sp, weight = Medium, color = if (isOn) Color.White else colors.ink, lines = 1)
        if (count > 0) Text(count.toString(), size = 13.sp, color = if (isOn) Color.White.copy(alpha = 0.8f) else colors.ink3, hasEvenDigits = true, lines = 1)
    }
}
