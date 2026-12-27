package app.waftmail.features.accounts

import androidx.compose.animation.core.AnimationVector3D
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Ease
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.TwoWayConverter
import androidx.compose.animation.core.animateValueAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.stores.AddMailboxStart
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Fold
import app.waftmail.ui.LocalFolds
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Medium
import app.waftmail.ui.Motion
import app.waftmail.ui.Room
import app.waftmail.ui.Semibold
import app.waftmail.ui.Slide
import app.waftmail.ui.SystemBars
import app.waftmail.ui.Text
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberSlide
import app.waftmail.ui.str
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay

/** How the page comes and goes. */
@Stable
private class Flight(isHere: Boolean, scope: CoroutineScope) {
    /** 1: the page is above the window. */
    val away = Slide(if (isHere) 0f else 1f, scope)

    /** 1: the envelope has left it. */
    val envelope = Slide(0f, scope)
    val alpha = Slide(1f, scope)

    /** Nothing of it is left: it flew off, or faded behind a sheet. */
    var isGone by mutableStateOf(!isHere)
        private set

    /** The app has just started: the page takes over the picture of the launch screen, which fades in front of it. */
    var isLaunching by mutableStateOf(isHere)

    suspend fun leave(isCovered: Boolean) {
        if (isGone) return
        if (isCovered) return alpha.go(0f, spec = tween(250, easing = EaseOut)) { isGone = true }
        // The pages below are there first: building them would hold up the motion.
        delay(40)
        envelope.go(1f, spec = tween(450, easing = CubicBezierEasing(0.3f, 0f, 0.8f, 0.5f)))
        delay(120)
        away.go(1f, spec = Motion.spring(0.6, 1f)) {
            isGone = true
            envelope.put(0f)
        }
    }

    /** Comes down from above the window. */
    fun come() {
        if (isGone) {
            away.put(1f)
            isGone = false
        }
        if (alpha.goal != 1f) alpha.put(1f)
        if (envelope.goal != 0f) envelope.go(0f, spec = Motion.spring(0.6, 1f))
        if (away.goal != 0f) away.go(0f, spec = Motion.spring(0.6, 1f))
    }
}

/**
 * What there is while there is no mailbox: Waft's sky with its envelope. The first mailbox is added on a sheet
 * in front of it. Once that is there, the envelope flies off and the page follows it.
 */
@Composable
fun WelcomePage() {
    val isEmpty = app.accounts.isEmpty()
    val isCovered = app.router.presented.isNotEmpty()
    val scope = rememberCoroutineScope()
    val flight = remember { Flight(isEmpty, scope) }
    LaunchedEffect(isEmpty) { if (isEmpty) flight.come() else flight.leave(isCovered) }
    if (flight.isGone) return

    // Its lower edge is above the time and the battery by then.
    val isBehindBars by remember { derivedStateOf { flight.away.value < 0.8f } }
    if (isBehindBars) DisposableEffect(Unit) {
        SystemBars.areOnBlack = true
        onDispose { SystemBars.areOnBlack = false }
    }
    // The words and the buttons share what the picture leaves of a small display.
    val density = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides Density(density.density, minOf(density.fontScale, 1.5f))) { Sky(isCovered, flight) }
}

@Composable
private fun Sky(isCovered: Boolean, flight: Flight) {
    val plan = WelcomePlan.of(LocalRoom.current, LocalFolds.current.firstOrNull { it.isBent })
    val glide = tween<Stand>(700, easing = Ease)
    LaunchedEffect(flight) {
        delay(Motion.LAUNCH_SCREEN_FADES)
        flight.isLaunching = false
    }
    val mark = animateValueAsState(if (flight.isLaunching) WelcomePlan.launch(LocalRoom.current) else plan.mark, Stand.Converter, glide)
    val way = animateValueAsState(plan.way, Stand.Converter, glide)
    Box(
        Modifier.fillMaxSize().graphicsLayer {
            // Far enough that it is still quick when its lower edge leaves the window.
            translationY = -1.2f * size.height * flight.away.value
            alpha = flight.alpha.value
        // Neither touches nor TalkBack reach the pages below.
        }.welcomeSky().pointerInput(Unit) {}.semantics { paneTitle = "Waft" },
    ) {
        WelcomeWind(isBlowing = !isCovered)
        Layout({
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                WelcomeMark(isPaused = isCovered, isNamed = !flight.isLaunching) { flight.envelope.value }
                Rising(!flight.isLaunching, 100) {
                    // What is set wide also has its gap behind the last letter.
                    Text(str(R.string.email_made_lighter), Modifier.padding(start = 5.dp), 18.sp, color = Color.White.copy(alpha = 0.94f), lines = 2, align = TextAlign.Center, tracking = 5.sp)
                }
            }
            Rising(!flight.isLaunching, 250) { WayIn() }
        }) { (picture, buttons), constraints ->
            val upper = picture.measure(Constraints.fixedWidth(plan.wordsWidth.dp.roundToPx()))
            val lower = buttons.measure(Constraints.fixedWidth(way.value.size.dp.roundToPx()))
            layout(constraints.maxWidth, constraints.maxHeight) {
                val middle = (WelcomePlan.MARK / 2).dp.toPx()
                upper.placeWithLayer((mark.value.x.dp - (plan.wordsWidth / 2).dp).roundToPx(), (mark.value.y.dp.toPx() - middle).toInt()) {
                    scaleX = mark.value.size
                    scaleY = mark.value.size
                    transformOrigin = TransformOrigin(0.5f, middle / upper.height)
                }
                lower.place(way.value.x.dp.roundToPx() - lower.width / 2, way.value.y.dp.roundToPx() - lower.height / 2)
            }
        }
    }
}

@Composable
private fun WayIn() = Column(verticalArrangement = Arrangement.spacedBy(6.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    fun add(start: AddMailboxStart) = app.router.present(SheetRoute.AddMailbox(start))
    Box(
        Modifier.pressable(scale = 0.975f, corner = 27.dp) { add(AddMailboxStart.Providers) }.background(Color.White, CircleShape).fillMaxWidth().heightIn(min = 54.dp),
        Alignment.Center,
    ) { Text(str(R.string.get_started), weight = Semibold, color = Color(0xff0a4fe6)) }
    Box(Modifier.pressable { add(AddMailboxStart.Backup) }.heightIn(min = 44.dp).padding(horizontal = 24.dp), Alignment.Center) {
        Text(str(R.string.restore_from_backup), size = 16.sp, weight = Medium, color = Color.White.copy(alpha = 0.92f))
    }
}

/** Comes up from below, a moment after what it belongs to. */
@Composable
private fun Rising(isHere: Boolean, after: Int, content: @Composable () -> Unit) {
    val here = rememberSlide()
    LaunchedEffect(isHere) { if (isHere) here.go(1f, spec = tween(700, after, Ease)) }
    Box(Modifier.graphicsLayer {
        alpha = here.value
        translationY = (1 - here.value) * 24.dp.toPx()
    }) { content() }
}

/** Where the middle of something stands in the window, in dp, and its size. */
@Immutable
data class Stand(val x: Float, val y: Float, val size: Float) {
    companion object {
        val Converter = TwoWayConverter<Stand, AnimationVector3D>({ AnimationVector3D(it.x, it.y, it.size) }, { Stand(it.v1, it.v2, it.v3) })
    }
}

/**
 * Where the mark, with the words below it, and the buttons stand. On a display that is folded like a book, or a
 * low one, they are beside each other. One that stands on a table shows the picture on its upper half and has
 * the buttons on the lower.
 */
@Immutable
data class WelcomePlan(
    /** Its size is a scale. */
    val mark: Stand,
    val wordsWidth: Float,
    /** Its size is a width. */
    val way: Stand,
) {
    companion object {
        /** How high the mark, the words and the buttons are. */
        const val MARK = 271f
        private const val WORDS = 34f
        private const val WAY = 104f

        /** As drawable/envelope.xml has it: the envelope alone, in the middle of the window. It is the upper part of the mark. */
        fun launch(room: Room) = Stand(room.width.value / 2, room.height.value / 2 + 43 * 0.78f, 0.78f)

        fun of(room: Room, fold: Fold?): WelcomePlan {
            val width = room.width.value
            val height = room.height.value
            val top = room.top.value + 8
            val bottom = height - room.bottom.value
            if (fold?.isUpright == true || height < 560 && width >= 520) {
                val left = if (fold?.isUpright == true) fold.start.value else width / 2
                val right = if (fold?.isUpright == true) fold.end.value else width / 2
                return WelcomePlan(
                    mark(left / 2 + 8, 0.45f * height, left - 32, top, bottom - 8), left - 32,
                    Stand((right + width) / 2, height / 2, minOf(width - right - 56, 340f)),
                )
            }
            val wordsWidth = minOf(width - 56, 420f)
            val wayWidth = minOf(width - 56, 400f)
            if (fold != null) {
                val low = fold.end.value
                return WelcomePlan(mark(width / 2, fold.start.value / 2, wordsWidth, top, fold.start.value - 8), wordsWidth, Stand(width / 2, (low + bottom) / 2, wayWidth))
            }
            val way = bottom - 18 - WAY / 2
            return WelcomePlan(mark(width / 2, 0.393f * height, wordsWidth, top, way - WAY / 2 - 14), wordsWidth, Stand(width / 2, way, wayWidth))
        }

        /** As near to [y] as the room between [top] and [bottom] lets it, and smaller where that is too low. */
        private fun mark(x: Float, y: Float, width: Float, top: Float, bottom: Float): Stand {
            val size = minOf(1f, (bottom - top) / (MARK + WORDS), width / 232)
            val half = MARK / 2 * size
            return Stand(x, minOf(maxOf(y, top + half), bottom - half - WORDS * size), size)
        }
    }
}
