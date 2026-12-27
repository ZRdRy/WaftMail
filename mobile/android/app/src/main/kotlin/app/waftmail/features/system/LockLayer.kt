package app.waftmail.features.system

import android.app.Activity
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.stores.app
import app.waftmail.system.DeviceLock
import app.waftmail.ui.Bold
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalFolds
import app.waftmail.ui.Logo
import app.waftmail.ui.Motion
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberSlide
import app.waftmail.ui.str

/** The cover over the mail, above everything else. Nothing behind it can be touched or read. */
@Composable
fun LockLayer() {
    LocalActivity.current?.let { KeptOutOfRecents(it, app.prefs.lock) }
    val isCovered = lock.isCovered
    val cover = rememberSlide(if (isCovered) 1f else 0f)
    LaunchedEffect(isCovered) {
        when {
            !isCovered -> cover.go(0f, spec = Motion.spring(0.3))
            lock.isByHand -> cover.go(1f, spec = Motion.quick())
            else -> cover.put(1f)
        }
    }
    if (!isCovered && cover.value <= 0f) return
    val name = str(R.string.waft_is_locked)
    val palette = colors
    Cover(
        name,
        Modifier
            // Whoever comes back to the app does not see one frame of the mail.
            .graphicsLayer { alpha = if (lock.isCovered && !lock.isByHand) 1f else cover.value.coerceIn(0f, 1f) }
            .background(Brush.verticalGradient(0f to palette.skyTop, 0.62f to palette.paper))
            // Touches reach the pages again at once, not when the cover has faded.
            .then(if (isCovered) Modifier.pointerInput(Unit) {} else Modifier)
            .semantics { paneTitle = name },
    )
    if (!isCovered) return
    val focus = LocalFocusManager.current
    LaunchedEffect(Unit) { focus.clearFocus(force = true) }
    val activity = LocalActivity.current
    BackHandler { activity?.moveTaskToBack(true) }
}

/** What is locked, and how to open it: together in the middle, or on the two halves of a bent display. */
@Composable
private fun Cover(name: String, modifier: Modifier) {
    val fold = LocalFolds.current.firstOrNull { it.isBent }
    Layout(
        contents = listOf(
            {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Logo(84.dp)
                    Text(name, Modifier.padding(top = 18.dp).semantics { heading() }, 23.sp, Bold, align = TextAlign.Center)
                }
            },
            { Key() },
        ),
        modifier,
    ) { (first, second), constraints ->
        val width = constraints.maxWidth
        val height = constraints.maxHeight
        val gap = 44.dp.roundToPx()
        val loose = constraints.copy(minWidth = 0, minHeight = 0, maxWidth = width - 48.dp.roundToPx())
        val what = first.first().measure(loose)
        val how = second.first().measure(loose)
        layout(width, height) {
            if (fold != null || height < what.height + gap + how.height) {
                val isUpright = fold?.isUpright ?: true
                val end = fold?.start?.roundToPx() ?: (width / 2)
                val start = fold?.end?.roundToPx() ?: (width / 2)
                if (isUpright) {
                    what.place((end - what.width) / 2, (height - what.height) / 2)
                    how.place(start + (width - start - how.width) / 2, (height - how.height) / 2)
                } else {
                    what.place((width - what.width) / 2, (end - what.height) / 2)
                    how.place((width - how.width) / 2, start + (height - start - how.height) / 2)
                }
            } else {
                val top = (height - what.height - gap - how.height) / 2
                what.place((width - what.width) / 2, top)
                how.place((width - how.width) / 2, top + what.height + gap)
            }
        }
    }
}

@Composable
private fun Key() {
    // It may have changed in the system's settings meanwhile.
    val kind = remember(lock.isCovered) { DeviceLock.kind }
    val isAsking = lock.isAsking
    val hint = str(if (isAsking) R.string.checking else kind.hint)
    Column(Modifier.pressable(scale = 0.94f, corner = 28.dp, onClick = lock::unlock), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(Modifier.size(92.dp), Alignment.Center) {
            Crossfade(lock.state == AppLock.State.Recognised) { isDone ->
                Icon(if (isDone) R.drawable.ic_check else kind.icon, if (isAsking) Modifier.pulsing() else Modifier, 54.dp, if (isDone) colors.positive else colors.brand)
            }
        }
        Text(hint, Modifier.padding(horizontal = 16.dp, vertical = 12.dp), 15.sp, color = colors.ink2, align = TextAlign.Center)
    }
}

@Composable
private fun Modifier.pulsing(): Modifier {
    val pulse by rememberInfiniteTransition().animateFloat(1f, 0.35f, infiniteRepeatable(tween(700), RepeatMode.Reverse))
    return graphicsLayer { alpha = pulse }
}

@get:DrawableRes
private val DeviceLock.Kind.icon: Int
    get() = when (this) {
        DeviceLock.Kind.Fingerprint, DeviceLock.Kind.Either -> R.drawable.ic_fingerprint
        DeviceLock.Kind.Face -> R.drawable.ic_familiar_face_and_zone
        DeviceLock.Kind.ScreenLock, DeviceLock.Kind.None -> R.drawable.ic_lock
    }

@get:StringRes
private val DeviceLock.Kind.hint: Int
    get() = when (this) {
        DeviceLock.Kind.Fingerprint -> R.string.tap_to_unlock_with_your_fingerprint
        DeviceLock.Kind.Face -> R.string.tap_to_unlock_with_your_face
        DeviceLock.Kind.Either -> R.string.tap_to_unlock_with_your_fingerprint_2
        DeviceLock.Kind.ScreenLock, DeviceLock.Kind.None -> R.string.tap_to_unlock_with_your_screen
    }

/** The system's list of recent apps shows no picture of the mail behind the lock. */
@Composable
private fun KeptOutOfRecents(activity: Activity, isOn: Boolean) = SideEffect {
    if (DeviceLock.leavesScreenshots) activity.setRecentsScreenshotEnabled(!isOn)
    // As the app is left, it would be too late for that.
    else activity.window.setFlags(if (isOn) WindowManager.LayoutParams.FLAG_SECURE else 0, WindowManager.LayoutParams.FLAG_SECURE)
}
