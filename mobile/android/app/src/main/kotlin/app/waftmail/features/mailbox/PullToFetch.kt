package app.waftmail.features.mailbox

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.stores.app
import app.waftmail.ui.Drift
import app.waftmail.ui.Envelope
import app.waftmail.ui.Finger
import app.waftmail.ui.Haptic
import app.waftmail.ui.Motion
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.str
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Pulling the list down to fetch mail: an envelope follows the finger, waits on the wind while the mail
 * is fetched, and flies off.
 */
@Stable
class PullToFetch : NestedScrollConnection {
    val finger = Finger()

    enum class Phase { Idle, Fetching, Leaving }

    /** What to say about the last time, for a few seconds. */
    sealed interface Outcome {
        data class Received(val count: Int) : Outcome
        data object NothingNew : Outcome
        data object Offline : Outcome
        data object Failed : Outcome
    }

    var phase by mutableStateOf(Phase.Idle)
        private set

    /** Letting go now fetches. */
    var isArmed by mutableStateOf(false)
        private set
    var outcome by mutableStateOf<Outcome?>(null)
        private set

    /** How far the page is below its place, in pixels. */
    var pulled by mutableFloatStateOf(0f)
        private set

    /** Fetches, and says how it went. */
    var fetch: suspend () -> Outcome = { Outcome.NothingNew }
    var density = Density(app.context)

    /** Brings the list to its beginning. */
    var toTop: suspend () -> Unit = {}

    private var moving: Job? = null
    private var forgetting: Job? = null

    private val mark get() = with(density) { MARK.toPx() }
    private val room get() = with(density) { ROOM.toPx() }

    /** The page would come this far down if the finger went on forever: it follows less and less. */
    private val stretch get() = with(density) { 800.dp.toPx() }

    // The finger

    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
        if (source != NestedScrollSource.UserInput || !finger.isMoving || pulled <= 0f) return Offset.Zero
        moving?.cancel()
        if (available.y >= 0) return Offset.Zero
        val way = wayFor(pulled) + available.y
        put(way)
        // What is left of a movement that closes the gap scrolls the list.
        return Offset(0f, available.y - minOf(0f, way))
    }

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        if (source != NestedScrollSource.UserInput || !finger.isMoving || available.y <= 0) return Offset.Zero
        moving?.cancel()
        put(wayFor(pulled) + available.y)
        return Offset(0f, available.y)
    }

    override suspend fun onPreFling(available: Velocity): Velocity {
        if (pulled <= 0f) return Velocity.Zero
        val goes = isArmed
        isArmed = false
        if (goes && phase == Phase.Idle) start() else settle()
        return available
    }

    private fun put(way: Float) {
        pulled = if (way <= 0) 0f else stretch * (1 - 1 / (way * 0.55f / stretch + 1))
        val isBelow = phase == Phase.Idle && pulled > mark
        if (isBelow == isArmed) return
        isArmed = isBelow
        if (isBelow) Haptic.reached() else Haptic.receded()
    }

    /** The way the finger has gone for that. */
    private fun wayFor(pulled: Float) = if (pulled <= 0) 0f else (1 / (1 - pulled / stretch) - 1) * stretch / 0.55f

    /** Back to where the page belongs: at its top, or a little lower while mail is fetched. */
    private fun settle() {
        val goal = if (phase == Phase.Idle) 0f else room
        moving?.cancel()
        moving = app.motion.launch { animate(pulled, goal, 0f, Motion.standard()) { now, _ -> pulled = now } }
    }

    // Fetching

    /** Fetches without a pull, from the menu. */
    fun startFromMenu() {
        if (phase != Phase.Idle) return
        app.motion.launch {
            toTop()
            start()
        }
    }

    private fun start() {
        phase = Phase.Fetching
        outcome = null
        forgetting?.cancel()
        settle()
        app.scope.launch {
            // Even a quick answer lets the envelope be seen.
            val outcome = coroutineScope {
                val answer = async { fetch() }
                delay(900)
                answer.await()
            }
            phase = Phase.Leaving
            delay(330)
            this@PullToFetch.outcome = outcome
            phase = Phase.Idle
            settle()
            forgetting = launch {
                delay(4000)
                this@PullToFetch.outcome = null
            }
        }
    }

    companion object {
        val MARK = 78.dp
        private val ROOM = 72.dp
    }
}

/** The envelope above the page. */
@Composable
fun PullEnvelope(pull: PullToFetch, modifier: Modifier = Modifier) {
    val isSeen by remember(pull) { derivedStateOf { pull.pulled > 1 || pull.phase != PullToFetch.Phase.Idle } }
    if (!isSeen) return
    val phase = pull.phase
    val away by animateFloatAsState(if (phase == PullToFetch.Phase.Leaving) 1f else 0f, if (phase == PullToFetch.Phase.Leaving) tween(360, easing = OnTheWind) else tween(0))
    val said by animateFloatAsState(if (pull.isArmed) 1f else 0f, tween(120))
    Column(
        modifier.fillMaxWidth().height(70.dp).graphicsLayer { translationY = pull.pulled - 74.dp.toPx() },
        Arrangement.spacedBy(4.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        Envelope(
            Modifier.graphicsLayer {
                val near = if (pull.phase == PullToFetch.Phase.Idle) (pull.pulled / PullToFetch.MARK.toPx()).coerceAtMost(1.4f) else 1f
                val size = (0.6f + 0.4f * near.coerceAtMost(1f)) * (1 - 0.3f * away)
                scaleX = size
                scaleY = size
                rotationZ = if (pull.phase == PullToFetch.Phase.Idle) 14 - 17 * near else -16 * away
                translationX = (1 - near) * -26.dp.toPx() + 150.dp.toPx() * away
                translationY = (1 - near) * 10.dp.toPx() - 70.dp.toPx() * away
                alpha = if (pull.phase == PullToFetch.Phase.Idle) ((near - 0.2f) * 1.6f).coerceIn(0f, 1f) else 1 - away
            },
            52.dp, if (phase == PullToFetch.Phase.Fetching) Drift.Hurrying else Drift.Still, colors.pick(0xffffffff, 0xffdfe9ff),
        )
        Text(str(R.string.release_to_check_mail), Modifier.graphicsLayer { alpha = said }, 12.sp, color = colors.ink2)
    }
}

private val OnTheWind = CubicBezierEasing(0.5f, 0f, 0.9f, 0.5f)
