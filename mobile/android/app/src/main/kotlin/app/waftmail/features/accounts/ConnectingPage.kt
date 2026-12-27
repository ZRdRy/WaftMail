package app.waftmail.features.accounts

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.ProviderKind
import app.waftmail.features.accounts.AddMailboxModel.Step
import app.waftmail.stores.Prefs
import app.waftmail.stores.app
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.CellGroup
import app.waftmail.ui.Drift
import app.waftmail.ui.Envelope
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.Segments
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.rememberSlide
import app.waftmail.ui.str
import kotlinx.coroutines.delay

/** The minute between "connect" and the first mail, step by step. */
@Composable
fun ConnectingPage(model: AddMailboxModel) {
    var isSlow by remember { mutableStateOf(false) }
    // The page of the web sign-in lies over this one; time only counts once it is gone.
    val isOnWeb = WebSignIn.isOpen
    LaunchedEffect(model.step, isOnWeb) {
        isSlow = false
        if (model.step >= Step.Folders || isOnWeb) return@LaunchedEffect
        delay(8_000)
        isSlow = true
    }
    val isShort = LocalRoom.current.isShort
    SheetPage(str(R.string.connecting_2), model.back?.let { model::goBack }, hasButton = model.back != null) {
        Envelope(Modifier.padding(top = if (isShort) 8.dp else 58.dp), width = 140.dp, drift = Drift.Floating, paper = colors.pick(0xffffffff, 0xffdfe9ff), isPaused = isOnWeb)
        Column(Modifier.padding(top = if (isShort) 14.dp else 46.dp)) {
            val steps = listOf(Step.Servers to str(R.string.find_the_mail_servers), Step.Login to str(R.string.sign_in_2), Step.Folders to str(R.string.read_the_folders), Step.Receiving to str(R.string.start_receiving_mail))
            for ((step, name) in steps) {
                val state = if (model.step > step) StepState.Done else if (model.step == step) StepState.Active else StepState.Waiting
                val said = str(state.title)
                Row(
                    Modifier.semantics(true) { stateDescription = said }.padding(vertical = 9.dp), Arrangement.spacedBy(13.dp), Alignment.CenterVertically,
                ) {
                    StepMark(state)
                    Text(name, color = if (state == StepState.Waiting) colors.ink4 else colors.ink)
                }
            }
        }
        val slow by animateFloatAsState(if (isSlow) 1f else 0f)
        if (slow > 0) Text(str(R.string.the_server_is_slow_to_answer), Modifier.padding(top = 26.dp).graphicsLayer { alpha = slow }, 14.sp, color = colors.ink3)
    }
}

private enum class StepState(val title: Int) { Waiting(R.string.not_started), Active(R.string.text_in_progress), Done(R.string.completed) }

/** The circle in front of a step: empty, turning, or done. */
@Composable
private fun StepMark(state: StepState) {
    val done by animateFloatAsState(if (state == StepState.Done) 1f else 0f, tween(300))
    val ring = if (state == StepState.Waiting) colors.wash2 else colors.brandSoft
    val brand = colors.brand
    val turn = if (state == StepState.Active) rememberInfiniteTransition().animateFloat(0f, 360f, infiniteRepeatable(tween(800, easing = LinearEasing))) else null
    Box(Modifier.size(25.dp), Alignment.Center) {
        Canvas(Modifier.size(25.dp)) {
            val line = 2.dp.toPx()
            drawCircle(ring, size.minDimension / 2 - line / 2, alpha = 1 - done, style = Stroke(line))
            if (turn != null) drawArc(brand, turn.value - 90, 97f, false, Offset(line / 2, line / 2), Size(size.width - line, size.height - line), style = Stroke(line, cap = StrokeCap.Round))
        }
        Box(
            Modifier.graphicsLayer {
                alpha = done
                scaleX = 0.6f + 0.4f * done
                scaleY = scaleX
            }.size(25.dp).background(colors.positive, CircleShape),
            Alignment.Center,
        ) { Icon(R.drawable.ic_check_bold, size = 17.dp, tint = Color.White) }
    }
}

/** The mailbox is there and mail is coming in: how much of it to keep, and whether to be told. */
@Composable
fun ConnectedPage(model: AddMailboxModel) {
    val account = model.added
    // What was chosen when the page opened, to know whether there is more mail to fetch now.
    val firstRange = remember { app.settings.syncWindowDays }
    var notifies by remember { mutableStateOf(app.settings.newMailNotifications) }
    DisposableEffect(Unit) {
        onDispose {
            // However the page is left. Android asks its own question about notifications once the inbox is on the screen.
            if (notifies != app.settings.newMailNotifications && account != null) {
                if (notifies) app.updateSettings { it.copy(newMailNotifications = true) } else app.prefs.notifyScopes += account.id to Prefs.NotifyScope.None
            }
            // A longer range has more to fetch than the sync that is running knows of.
            if (firstRange != app.settings.syncWindowDays) app.attempt { app.core.sync(null) }
        }
    }
    val popped = rememberSlide()
    LaunchedEffect(Unit) { popped.go(1f, spec = Motion.spring(0.42, 0.6f)) }
    SheetPage("", hasButton = false) {
        Column(Modifier.padding(start = 30.dp, end = 30.dp, bottom = 30.dp), Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally) {
            Box(
                Modifier.padding(top = if (LocalRoom.current.isShort) 0.dp else 24.dp, bottom = 14.dp).graphicsLayer {
                    alpha = popped.value.coerceIn(0f, 1f)
                    scaleX = 0.4f + 0.6f * popped.value
                    scaleY = scaleX
                }.size(74.dp).background(colors.positive, CircleShape),
                Alignment.Center,
            ) { Icon(R.drawable.ic_check_bold, size = 42.dp, tint = Color.White) }
            val name = account?.takeIf { it.provider != ProviderKind.CustomImap }?.let { str(MailService.of(it.provider).title) }
            Text(
                if (name == null) str(R.string.mailbox_connected) else if (name.last().code < 128) str(R.string.connected, name) else str(R.string.connected_2, name),
                Modifier.semantics { heading() }, 24.sp, Semibold, align = TextAlign.Center, isBalanced = true,
            )
            if (account != null) Text(account.email, size = 15.5.sp, color = colors.ink2, lines = 1, overflow = TextOverflow.MiddleEllipsis)
            Text(str(R.string.recent_mail_comes_first_older_mail), size = 15.5.sp, color = colors.ink2, align = TextAlign.Center, isBalanced = true)
        }
        Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, bottom = 22.dp), Arrangement.spacedBy(8.dp)) {
            Text(str(R.string.mail_to_keep), Modifier.padding(horizontal = 16.dp).semantics { heading() }, 13.sp, Semibold, colors.ink2)
            val ranges = MailRange.choices(app.settings.syncWindowDays)
            Segments(ranges.map { str(it.shortTitle) }, ranges.indexOf(MailRange(app.settings.syncWindowDays))) { at -> app.updateSettings { it.copy(syncWindowDays = ranges[at].days) } }
            Text(
                if (app.accounts.size > 1) str(R.string.this_applies_to_all_mailboxes_downloaded) else str(R.string.downloaded_mail_is_kept_and_you),
                Modifier.padding(horizontal = 16.dp), 13.sp, color = colors.ink3,
            )
        }
        CellGroup { ToggleCell(str(R.string.new_mail_notifications), str(R.string.including_one_tap_copy_for_codes), notifies) { notifies = it } }
        Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 10.dp), Arrangement.spacedBy(8.dp)) {
            GoToInbox()
            WideButton(str(R.string.add_another), kind = ButtonKind.Plain, onClick = model::addAnother)
        }
    }
}
