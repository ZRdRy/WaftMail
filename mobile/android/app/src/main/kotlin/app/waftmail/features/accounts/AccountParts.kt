package app.waftmail.features.accounts

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.SeekableTransitionState
import androidx.compose.animation.core.rememberTransition
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.ProviderKind
import app.waftmail.features.accounts.ConnectionIssue.Remedy
import app.waftmail.stores.MailList
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.Cell
import app.waftmail.ui.CellValue
import app.waftmail.ui.GivesWay
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Mark
import app.waftmail.ui.Medium
import app.waftmail.ui.MenuBuilder
import app.waftmail.ui.Motion
import app.waftmail.ui.ProviderIcon
import app.waftmail.ui.Selectable
import app.waftmail.ui.Semibold
import app.waftmail.ui.SheetColumn
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.Unfolding
import app.waftmail.ui.WideButton
import app.waftmail.ui.clearOfKeyboard
import app.waftmail.ui.colors
import app.waftmail.ui.fillsSheet
import app.waftmail.ui.isInFront
import app.waftmail.ui.menus
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** The icon of a mail service, large, above the page that is about one mailbox. On a card it lies flat. */
@Composable
fun LogoTile(provider: ProviderKind, modifier: Modifier = Modifier, email: String = "", size: Dp = 66.dp, isRaised: Boolean = true) {
    val shape = RoundedCornerShape(size / 3)
    val shade = Color(0xff183060)
    Box(modifier.shadow(if (isRaised) 7.dp else 0.dp, shape, ambientColor = shade, spotColor = shade)) { ProviderIcon(provider, email = email, size = size, radius = size / 3) }
}

/** A cell whose value is chosen from a menu. */
@Composable
fun MenuCell(title: String, value: String, build: MenuBuilder.() -> Unit) {
    val menu = rememberMenu(build = build)
    Cell(title, onClick = menu::open) { Box(menu.anchor) { CellValue(value, Mark.Choice) } }
}

/** A button in the text: a link to a page, or something small to do. */
@Composable
fun LinkButton(title: String, modifier: Modifier = Modifier, size: TextUnit = 15.sp, onClick: () -> Unit) {
    Box(modifier.pressable(corner = 10.dp, onClick = onClick).heightIn(min = 44.dp).padding(horizontal = 10.dp), Alignment.Center) {
        Text(title, size = size, weight = Medium, color = colors.brandText)
    }
}

/** Adding is done, and the sheet with it: on to the inbox of all mailboxes. */
@Composable
fun GoToInbox(kind: ButtonKind = ButtonKind.Prominent) {
    val sheet = LocalSheet.current
    WideButton(str(R.string.go_to_inbox), kind = kind) {
        app.scoped = null
        sheet?.close()
        app.router.go(Route.Mails(MailList.Inbox))
    }
}

// What is there only now and then

/** What [value] was before it went, for something that still glides away. */
@Composable
fun <T : Any> rememberLast(value: T?): T? {
    val last = remember { arrayOf<Any?>(null) }
    if (value != null) last[0] = value
    @Suppress("UNCHECKED_CAST")
    return last[0] as T?
}

/** Glides open when there is something to show, and closed when there no longer is. */
@Composable
fun <T : Any> Appearing(value: T?, content: @Composable (T) -> Unit) {
    val shown = rememberLast(value)
    Unfolding(value != null) { if (shown != null) content(shown) }
}

/**
 * A sheet of a page, open for as long as this is part of it. [name] tells it from the others. [onClose] runs
 * when the user has put it away. Behind another page, it waits until that is closed.
 */
@Composable
fun PageSheet(name: String, onClose: () -> Unit, content: @Composable () -> Unit) = key(name) {
    val sheet = remember { SheetRoute.Own(name, content = content) }
    val latest by rememberUpdatedState(onClose)
    val isInFront by rememberUpdatedState(isInFront)
    LaunchedEffect(sheet) {
        snapshotFlow { isInFront }.first { it }
        app.router.present(sheet)
        snapshotFlow { app.router.isPresented(sheet) }.first { !it }
        latest()
    }
    DisposableEffect(sheet) { onDispose { app.router.dismiss(sheet) } }
}

// Pages

/**
 * A page of a sheet that is as high as the window: what is on it scrolls below the bar with the title, and
 * stays clear of the keyboard. [hasButton]: there is a way back, or out where there is no page before it.
 */
@Composable
fun SheetPage(title: String, onBack: (() -> Unit)? = null, hasButton: Boolean = true, content: @Composable ColumnScope.() -> Unit) {
    val room = LocalRoom.current
    SharedLabels {
        SheetColumn(Modifier.fillMaxSize().background(colors.sheet), least = { 64.dp.roundToPx() + room.keyboard() }, isFull = true) {
            GivesWay(1) { SheetHeader(title, closeIcon = if (onBack == null) R.drawable.ic_close else R.drawable.ic_arrow_back, hasButton = hasButton, onClose = onBack) }
            Column(
                Modifier.fillsSheet().clearOfKeyboard().verticalScroll(rememberScrollState()).fillMaxWidth().padding(bottom = room.bottom + 16.dp),
                horizontalAlignment = Alignment.CenterHorizontally, content = content,
            )
        }
    }
}

/**
 * The pages of a flow in a sheet: a further one comes from the right, and going back to [back] follows the
 * finger. `null`: there is no way back from here.
 */
@Composable
fun <T> SheetPages(page: T, back: T?, onBack: () -> Unit, isFurther: (T, T) -> Boolean, content: @Composable (T) -> Unit) {
    val state = remember { SeekableTransitionState(page) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(page) { state.animateTo(page) }
    PredictiveBackHandler(back != null && isInFront && menus.open == null && app.toasts.question == null) { gesture ->
        try {
            gesture.collect { if (back != null) state.seekTo(it.progress * 0.42f, back) }
            onBack()
        } catch (stayed: CancellationException) {
            scope.launch { state.animateTo(page) }
            throw stayed
        }
    }
    rememberTransition(state).AnimatedContent(transitionSpec = {
        val spec = Motion.standard<IntOffset>()
        if (isFurther(targetState, initialState)) {
            slideInHorizontally(spec) { it } togetherWith slideOutHorizontally(spec) { -(it * 0.28f).toInt() }
        } else {
            (slideInHorizontally(spec) { -(it * 0.28f).toInt() } togetherWith slideOutHorizontally(spec) { it }).apply { targetContentZIndex = -1f }
        }
    }) { content(it) }
}

// What went wrong

/** Shows an issue below the fields it is about. Where these reach down to the keyboard, they make room for it. */
@Composable
fun IssueCard(issue: ConnectionIssue, modifier: Modifier = Modifier, act: (Remedy) -> Unit = {}) {
    val place = remember { BringIntoViewRequester() }
    LaunchedEffect(issue) {
        // Once it has unfolded.
        delay(300)
        place.bringIntoView()
    }
    Row(
        Modifier.bringIntoViewRequester(place).then(modifier).padding(horizontal = 16.dp).fillMaxWidth().background(colors.amberSoft, RoundedCornerShape(18.dp)).padding(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 12.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        Box(Modifier.height(20.dp), Alignment.Center) { Icon(R.drawable.ic_error, size = 20.dp, tint = colors.amber) }
        Column(Modifier.weight(1f)) {
            Column(Modifier.semantics(true) { liveRegion = LiveRegionMode.Polite }, Arrangement.spacedBy(3.dp)) {
                Text(str(issue.title), size = 15.sp, weight = Semibold)
                Text(str(issue.advice), size = 14.sp, color = colors.ink2, lineSpacing = 2f)
            }
            if (issue.detail != null) Selectable(Modifier.padding(top = 5.dp)) { Text(issue.detail, size = 12.sp, color = colors.ink3) }
            if (issue.remedy != null) {
                Box(
                    Modifier.pressable(corner = 8.dp) { if (issue.remedy == Remedy.OpenSettings) openSettings() else act(issue.remedy) }.heightIn(min = 40.dp),
                    Alignment.CenterStart,
                ) { Text(str(issue.remedy.title), size = 15.sp, weight = Semibold, color = colors.brandText) }
            }
        }
    }
}

private val Remedy.title: Int
    get() = when (this) {
        Remedy.ReceiveOnly -> R.string.receive_only_for_now
        Remedy.SignInWithMicrosoft -> R.string.sign_in_with_microsoft
        Remedy.SearchAgain -> R.string.search_again
        Remedy.EditServers -> R.string.check_servers
        Remedy.ChooseAnother -> R.string.add_another_mailbox
        is Remedy.RenewLogin -> if (isOnWeb) R.string.sign_in_again_2 else R.string.update_its_password
        is Remedy.ShowMailbox -> R.string.show_mailbox
        Remedy.OpenSettings -> R.string.open_settings
    }

/** Opens Waft's own page in the system's settings. */
private fun openSettings() {
    val page = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", app.context.packageName, null))
    app.activity?.startActivity(page)
}
