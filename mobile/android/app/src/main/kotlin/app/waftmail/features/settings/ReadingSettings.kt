package app.waftmail.features.settings

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.app
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.Haptic
import app.waftmail.ui.Motion
import app.waftmail.ui.Text
import app.waftmail.ui.ToggleCell
import app.waftmail.ui.Unfolding
import app.waftmail.ui.colors
import app.waftmail.ui.rememberSlide
import app.waftmail.ui.str
import java.text.NumberFormat
import kotlin.math.abs
import kotlin.math.roundToInt

/** How an open message looks, and what it may load or have checked. */
@Composable
fun ReadingSettings() {
    val settings = app.settings
    var senders by remember { mutableStateOf<Int?>(null) }
    WhileInView({ senders = runCatching { app.core.allowedImageSenders() }.getOrNull()?.size ?: senders }) {}
    CellPage(str(R.string.reading), beside = { ReviewGroup() }) {
        CellGroup(str(R.string.text_size)) {
            Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 18.dp, bottom = 12.dp), Arrangement.spacedBy(10.dp)) {
                val zoom by animateFloatAsState(settings.textZoom.toFloat(), Motion.quick())
                Text(str(R.string.the_forecast_says_saturday_will_be), Modifier.fillMaxWidth().heightIn(min = 58.dp), (17 * zoom).sp, lineSpacing = 5 * zoom)
                TextSizeControl(settings.textZoom) { size -> app.updateSettings { it.copy(textZoom = size) } }
            }
        }
        CellGroup(str(R.string.privacy)) {
            ToggleCell(str(R.string.block_remote_images), str(R.string.tap_in_the_message_to_show), settings.blockRemoteImages) { on -> app.updateSettings { it.copy(blockRemoteImages = on) } }
            ToggleCell(str(R.string.block_trackers), isOn = settings.blockTrackers) { on -> app.updateSettings { it.copy(blockTrackers = on) } }
            PageCell(str(R.string.senders_allowed_to_show_images), SettingsPage.ImageSenders, senders?.let(NumberFormat.getInstance()::format))
        }
    }
}

@Composable
private fun ReviewGroup() {
    var isOn by remember { mutableStateOf<Boolean?>(null) }
    WhileInView({ isOn = runCatching { app.core.autoReviewSecurity() }.getOrNull() ?: isOn }) {}
    CellGroup(str(R.string.word_display)) {
        ToggleCell(str(R.string.dim_messages_in_dark_mode), str(R.string.messages_with_a_white_background_turn), app.settings.darkenMessages) { on -> app.updateSettings { it.copy(darkenMessages = on) } }
    }
    val reviews = isOn ?: return
    CellGroup(str(R.string.ai_review), str(R.string.sends_the_sender_and_link_domains)) {
        ToggleCell(str(R.string.review_messages_with_ai_when_opened), isOn = reviews) { on ->
            isOn = on
            app.attempt {
                try {
                    app.core.setAutoReviewSecurity(on)
                } catch (error: Exception) {
                    isOn = !on
                    throw error
                }
            }
        }
        Unfolding(reviews && !app.aiEnabled) { AiHintCell() }
    }
}

private val Stops = listOf(0.9, 1.0, 1.1, 1.25)

/** Four sizes of text on a line, between a small and a large letter. */
@Composable
private fun TextSizeControl(zoom: Double, onChange: (Double) -> Unit) {
    // The desktop app can also set one in between.
    val at = Stops.indices.minBy { abs(Stops[it] - zoom) }
    val now by rememberUpdatedState(at)
    val change by rememberUpdatedState(onChange)
    val knob = rememberSlide(at.toFloat())
    var isHeld by remember { mutableStateOf(false) }
    LaunchedEffect(at, isHeld) { if (!isHeld) knob.go(at.toFloat()) }
    fun choose(stop: Int) {
        if (stop == now) return
        Haptic.tick()
        change(Stops[stop])
    }
    val name = str(R.string.text_size)
    val percent = NumberFormat.getPercentInstance().format(zoom)
    Row(
        Modifier.fillMaxWidth().clearAndSetSemantics {
            contentDescription = name
            stateDescription = percent
            progressBarRangeInfo = ProgressBarRangeInfo(at.toFloat(), 0f..3f, 2)
            setProgress { wanted ->
                choose(wanted.roundToInt().coerceIn(Stops.indices))
                true
            }
        },
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        Text(str(R.string.a), size = 14.sp, color = colors.ink2)
        val line = colors.wash2
        val dot = colors.ink4
        val edge = colors.hairline
        Canvas(Modifier.weight(1f).height(44.dp).pointerInput(Unit) {
            val margin = MARGIN.toPx()
            fun place(x: Float) = ((x - margin) / (size.width - 2 * margin) * 3).coerceIn(0f, 3f)
            awaitEachGesture {
                val down = awaitFirstDown()
                val first = awaitHorizontalTouchSlopOrCancellation(down.id) { change, _ -> change.consume() }
                if (first == null) {
                    // Tapped, unless the page was scrolled.
                    currentEvent.changes.firstOrNull { it.id == down.id && it.changedToUp() }?.let { choose(place(it.position.x).roundToInt()) }
                    return@awaitEachGesture
                }
                isHeld = true
                horizontalDrag(first.id) {
                    knob.put(place(it.position.x))
                    choose(place(it.position.x).roundToInt())
                    it.consume()
                }
                isHeld = false
            }
        }) {
            val margin = MARGIN.toPx()
            val step = (size.width - 2 * margin) / 3
            drawLine(line, Offset(margin, center.y), Offset(size.width - margin, center.y), 3.dp.toPx(), StrokeCap.Round)
            for (stop in Stops.indices) drawCircle(dot, 4.5.dp.toPx(), Offset(margin + step * stop, center.y))
            val middle = Offset(margin + step * knob.value, center.y)
            for (ring in 1..4) drawCircle(Color(0x0f0a1020), (13 + ring).dp.toPx(), middle.copy(y = middle.y + 1.5.dp.toPx()))
            drawCircle(edge, 13.5.dp.toPx(), middle)
            drawCircle(Color.White, 13.dp.toPx(), middle)
        }
        Text(str(R.string.a_2), size = 20.sp, color = colors.ink2)
    }
}

private val MARGIN = 16.dp
