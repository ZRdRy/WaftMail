package app.waftmail.features.system

import android.graphics.RectF
import android.os.Build
import androidx.compose.animation.Crossfade
import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.BlurEffect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.util.lerp
import app.waftmail.R
import app.waftmail.core.Participant
import app.waftmail.ui.Avatar
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalFolds
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.Semibold
import app.waftmail.ui.SystemBars
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberSlide
import app.waftmail.ui.str
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.roundToInt

/**
 * The login code that just arrived, at the top of the screen: the hole for the camera seems to open. On a
 * display without one in the middle of its edge it comes down from there.
 */
@Composable
fun CodeLayer() {
    val arrival = SignInCodes.arrival ?: return
    val isOpen = SignInCodes.isOpen
    val place = rememberPlace()
    val isDark = colors.isDark
    val openness = rememberSlide()

    // How far a finger pulls it down, or pushes it up.
    val pull = rememberSlide()
    LaunchedEffect(isOpen) {
        if (isOpen) openness.go(1f, spec = Motion.spring(0.46, 0.78f)) else openness.go(0f, spec = Motion.spring(0.36, 0.9f)) { SignInCodes.didClose() }
    }
    if (place.hole != null) {
        DisposableEffect(isOpen) {
            SystemBars.isClockHidden = isOpen
            onDispose { SystemBars.isClockHidden = false }
        }
    }
    val unit = LocalDensity.current.density
    fun size() = if (place.hole == null) 1f else maxOf(0f, openness.value + minOf(pull.value, 0f) / (130 * unit))
    fun seen() = ((size() - 0.45f) / 0.55f).coerceIn(0f, 1f)
    fun corner() = lerp((place.hole?.height ?: 0f) / 2, 42 * unit, size().coerceAtMost(1f))

    Row(
        Modifier
            .layout { capsule, constraints ->
                val placed = capsule.measure(Constraints())
                layout(constraints.maxWidth, constraints.maxHeight) {
                    val hole = place.hole
                    // It grows from the middle of the hole to the middle of its place.
                    val middle = if (hole == null) place.middle else lerp(hole.center.x, place.middle, size().coerceAtMost(1f))
                    val above = if (hole == null) (openness.value - 1) * (placed.height + place.top + 30 * unit) + minOf(pull.value, 0f) else 0f
                    placed.place((middle - placed.width / 2f).roundToInt(), (place.top + above).roundToInt())
                }
            }
            .draggable(
                rememberDraggableState { pull.put(pull.value + it) }, Orientation.Vertical, isOpen,
                onDragStarted = { SignInCodes.touched(true) },
                onDragStopped = { velocity ->
                    if (pull.value + velocity * 0.12f < -40 * unit) SignInCodes.close() else SignInCodes.touched(false)
                    pull.go(0f, spec = Motion.thrown())
                },
            )
            .clickable(null, null, isOpen, str(R.string.opens_this_message), onClick = SignInCodes::open)
            .graphicsLayer {
                shape = RoundedCornerShape(corner())
                clip = true
                shadowElevation = 22 * unit * openness.value.coerceIn(0f, 1f)
            }
            .drawWithContent {
                drawRect(Color.Black)
                drawContent()
                // Black on a dark page would have no edge.
                if (isDark) drawRoundRect(Color.White.copy(alpha = 0.16f * seen()), cornerRadius = CornerRadius(corner()), style = Stroke(1.5f * unit))
            }
            .layout { content, _ ->
                val placed = content.measure(Constraints.fixedWidth(place.width.roundToInt()))
                val part = size()
                val width = lerp(place.hole?.width ?: 0f, placed.width.toFloat(), part).roundToInt()
                val stretch = 26 * unit * (1 - exp(-maxOf(pull.value, 0f) / (90 * unit)))
                val height = (lerp(place.hole?.height ?: 0f, placed.height.toFloat(), part) + stretch).roundToInt()
                layout(width, height) {
                    placed.placeWithLayer((width - placed.width) / 2, 0) {
                        val seen = seen()
                        scaleX = 0.7f + 0.3f * seen
                        scaleY = scaleX
                        alpha = seen
                        if (Build.VERSION.SDK_INT >= 31 && seen < 1) renderEffect = BlurEffect((1 - seen) * 8 * unit, (1 - seen) * 8 * unit)
                    }
                }
            },
    ) { CodeRow(arrival, with(LocalDensity.current) { place.hole?.let { (it.height - 2 * unit).toDp() } ?: 18.dp }) }
}

/** Who sent it, the code, and the button. */
@Composable
private fun CodeRow(arrival: SignInCodes.Arrival, top: Dp) {
    val notch = arrival.notch
    val isCopied = SignInCodes.isCopied
    val sender: Participant? = arrival.letter?.participants?.let { all -> all.firstOrNull { it.displayName == notch.sender } ?: all.firstOrNull() }
    Row(Modifier.padding(start = 18.dp, end = 14.dp, top = top, bottom = 18.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Avatar(notch.sender, sender?.email.orEmpty())
        // Spoken digit by digit.
        val spoken = if (notch.opensLink) "${str(R.string.sent_a_sign_in_link, notch.sender)}, ${notch.value}" else "${str(R.string.sent_a_sign_in_code, notch.sender)}, ${notch.payload.toList().joinToString(" ")}"
        Column(
            Modifier.weight(1f).clearAndSetSemantics {
                contentDescription = spoken
                liveRegion = LiveRegionMode.Assertive
            },
        ) {
            Text(if (notch.opensLink) str(R.string.sign_in_link, notch.sender) else str(R.string.sign_in_code, notch.sender), size = 13.sp, color = Color.White.copy(alpha = 0.62f), lines = 1)
            val size = if (notch.opensLink) 19.sp else 25.sp
            Text(
                notch.value, size = size, weight = Semibold, color = Color.White, lines = 1, hasEvenDigits = true, tracking = if (notch.opensLink) 0.sp else 1.4.sp,
                autoSize = TextAutoSize.StepBased(size * 0.65f, size, 0.5.sp),
            )
        }
        val ground by animateColorAsState(if (isCopied) Color(0xff1fa05a) else Color(0xff2f74f0), Motion.quick())
        Row(
            Modifier.pressable(corner = 21.dp, onClick = SignInCodes::use).background(ground, CircleShape).heightIn(min = 42.dp).padding(horizontal = 16.dp),
            Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
        ) {
            Crossfade(isCopied) { Icon(if (it) R.drawable.ic_check else if (notch.opensLink) R.drawable.ic_arrow_outward else R.drawable.ic_content_copy, size = 18.dp, tint = Color.White) }
            Text(str(if (isCopied) R.string.copied else if (notch.opensLink) R.string.open_link else R.string.copy), size = 15.5.sp, weight = Semibold, color = Color.White, lines = 1)
        }
    }
}

/** Where the capsule sits, in pixels of the window. [hole]: the camera it comes out of. */
private class Place(val hole: Rect?, val middle: Float, val top: Float, val width: Float)

@Composable
private fun rememberPlace(): Place {
    val room = LocalRoom.current
    val density = LocalDensity.current
    val view = LocalView.current
    // The page on the right of a bent display is the one that is read; what lies across the fold is hard to.
    val fold = LocalFolds.current.firstOrNull { it.isUpright && it.isBent }
    return remember(room, density, fold) {
        with(density) {
            val from = fold?.end?.toPx() ?: 0f
            val whole = room.width.toPx()
            val width = whole - from
            val isSlender = room.width < 600.dp
            val hole = view.rootWindowInsets?.displayCutout?.let { cutout ->
                val edge = RectF(cutout.boundingRectTop)
                // Above the round hole the rectangle goes on to the edge of the display.
                if (Build.VERSION.SDK_INT >= 31) cutout.cutoutPath?.let { path -> RectF().also { path.computeBounds(it, true) }.takeIf { RectF.intersects(edge, it) }?.let(edge::set) }
                if (edge.height() > edge.width()) edge.top = edge.bottom - edge.width()
                val rim = 4.dp.toPx()
                Rect(edge.left - rim, edge.top - rim, edge.right + rim, edge.bottom + rim)
                    .takeIf { isSlender && !edge.isEmpty && edge.width() < whole * 0.35f && edge.top > 0 && abs(edge.centerX() - whole / 2) < whole * 0.1f }
            }
            Place(
                hole, from + width / 2,
                // Below the buttons of a wide window, which has them where the capsule would be.
                hole?.top ?: (room.top + if (isSlender) 2.dp else 56.dp).toPx(),
                minOf(width - 22.dp.toPx(), if (isSlender) Float.MAX_VALUE else 400.dp.toPx()),
            )
        }
    }
}
