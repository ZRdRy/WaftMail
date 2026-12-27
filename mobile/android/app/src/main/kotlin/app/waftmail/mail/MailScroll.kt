package app.waftmail.mail

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalDensity
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.Room
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/**
 * Where somebody is in a mail. It names a paragraph and not a height, so that it is found again on a
 * page of another width, or on one that was drawn anew.
 */
sealed interface MailPlace {
    /** A paragraph, and how much of it is above the place: 1 is its end, and more the room below it. */
    data class Text(val block: Int, val share: Double) : MailPlace

    /** In what the app shows above the mail or below it, that many points away. */
    data class Above(val distance: Float) : MailPlace
    data class Below(val distance: Float) : MailPlace
}

/** What scrolls the mails on a page. */
val LocalMailScroll = compositionLocalOf<MailScroll?> { null }

/**
 * Scrolls a page with mails on it, and keeps the reader's place while the page changes its shape, as
 * when a display is unfolded or turned: the lines in the upper part of what is in view stay there.
 */
@Stable
class MailScroll(val state: ScrollState, private val scope: CoroutineScope) {
    /** Pixels to a point. */
    internal var scale = 1f
    internal var room = Room()

    /** The mails on the page, and where they stand on it. */
    internal val mails = HashMap<MailBody, LayoutCoordinates>()
    private var content: LayoutCoordinates? = null

    /** Set while the page is on its way back to the place: it is not the reader who scrolls. */
    private var way: Job? = null

    /**
     * Where the page came to rest then. A page with more room cannot always scroll as far, and the place
     * stays the reader's for the next change.
     */
    private var arrival: Int? = null

    /** Belongs on what is scrolled, so that places are told within it. */
    fun Modifier.scrolledMails() = onPlaced { content = it }

    /** From the top of what scrolls. */
    private fun top(mail: MailBody): Float? {
        val page = content?.takeIf { it.isAttached } ?: return null
        return mails[mail]?.takeIf { it.isAttached }?.let { page.localPositionOf(it, Offset.Zero).y }
    }

    /** What the buttons at the top cover, and what is left below them. */
    private val bar get() = room.barBottom.value * scale
    private val inView get() = state.viewportSize - bar - room.bottom.value * scale

    /** Scrolls the page so that a place in the mail stands in its upper third, unless it is in view. */
    fun reveal(mail: MailBody, top: Float, height: Float) = scope.launch {
        val start = (top(mail) ?: return@launch) + top * scale
        val seen = state.value + bar
        if (start > seen + 60 * scale && start + height * scale < seen + inView - 90 * scale) return@launch
        state.animateScrollTo((start - bar - 56 * scale).roundToInt().coerceIn(0, state.maxValue), Motion.standard())
    }

    // Remembering the place

    internal suspend fun follow() = coroutineScope {
        launch {
            // The reader's own finger comes before the way back.
            state.interactionSource.interactions.collect { if (it is DragInteraction.Start) stop() }
        }
        snapshotFlow { state.isScrollInProgress }.collectLatest { isMoving ->
            if (isMoving || way != null) return@collectLatest
            delay(120)
            if (arrival?.let { abs(it - state.value) > 1 } == true) arrival = null
            remember()
        }
    }

    private fun stop() {
        way?.cancel()
        way = null
    }

    /** The place is in the mail it stands in, or else in the next one. */
    private suspend fun remember() {
        if (way != null || arrival != null || mails.isEmpty() || mails.keys.any { it.web?.isReady != true }) return
        val offset = state.value
        // At its top a page opens anyway.
        if (offset <= 1) return mails.keys.forEach { it.place = null }
        val line = offset + bar + inView * LINE
        val placed = mails.keys.mapNotNull { mail -> top(mail)?.let { mail to it } }.sortedBy { it.second }
        val (mail, top) = placed.firstOrNull { (mail, top) -> top + mail.height * scale > line } ?: placed.lastOrNull() ?: return
        val y = (line - top) / scale
        val place = if (y < 0) MailPlace.Above(-y) else if (y > mail.height) MailPlace.Below(y - mail.height) else mail.placeAt(y)
        if (state.value != offset || way != null) return
        for (other in mails.keys) other.place = if (other === mail) place else null
    }

    // Going back to it

    /** The page of a mail was drawn anew, or has another width. */
    fun comeBack(mail: MailBody) {
        val place = mail.place ?: return
        way?.cancel()
        way = scope.launch {
            goBack(place, mail)
            way = null
        }
    }

    /**
     * The page finds its height bit by bit: the mail is laid out, then its pictures come, and others above
     * it do the same. A device that is turned changes what is in view of it as well.
     */
    private suspend fun goBack(place: MailPlace, mail: MailBody) {
        var end = 0L
        var shape: Any? = null
        while (true) {
            val now = withFrameNanos { it }
            if (end == 0L) end = now + 1_500_000_000L
            if (now > end) return
            val seen = listOf(state.maxValue, state.viewportSize, room, mail.height, top(mail))
            if (shape == seen) continue
            shape = seen
            val y = mail.topOf(place) ?: continue
            val base = top(mail) ?: continue
            val offset = (base + y * scale - bar - inView * LINE).roundToInt().coerceIn(0, state.maxValue)
            arrival = offset
            if (abs(offset - state.value) > 1) state.scrollTo(offset)
        }
    }

    private companion object {
        /** How far down in what is in view the eyes are. */
        const val LINE = 0.25f
    }
}

/** Of a page that scrolls with [state]. */
@Composable
fun rememberMailScroll(state: ScrollState): MailScroll {
    val scope = rememberCoroutineScope()
    val scroll = remember(state) { MailScroll(state, scope) }
    scroll.scale = LocalDensity.current.density
    scroll.room = LocalRoom.current
    LaunchedEffect(scroll) { scroll.follow() }
    return scroll
}
