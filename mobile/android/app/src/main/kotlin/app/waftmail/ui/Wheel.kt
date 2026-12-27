package app.waftmail.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.snapping.rememberSnapFlingBehavior
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** One of many, on a wheel that is turned; [label] says what the wheel is for. */
@Composable
fun Wheel(count: Int, index: Int, label: String, modifier: Modifier = Modifier, align: TextAlign = TextAlign.Center, title: (Int) -> String, onChange: (Int) -> Unit) {
    val state = rememberLazyListState(index)
    val scope = rememberCoroutineScope()
    val latest by rememberUpdatedState(onChange)
    val middle by remember { derivedStateOf { state.firstVisibleItemIndex + if (state.firstVisibleItemScrollOffset > state.layoutInfo.visibleItemsInfo.firstOrNull().let { (it?.size ?: 1) / 2 }) 1 else 0 } }
    LaunchedEffect(middle) {
        val at = middle.coerceIn(0, count - 1)
        if (state.isScrollInProgress) Haptic.tick()
        latest(at)
    }
    LazyColumn(
        modifier.height(ROW * 5).clearAndSetSemantics {
            contentDescription = label
            stateDescription = title(middle.coerceIn(0, count - 1))
            progressBarRangeInfo = ProgressBarRangeInfo(middle.toFloat(), 0f..(count - 1).toFloat(), count - 2)
            setProgress { to -> scope.launch { state.scrollToItem(to.roundToInt().coerceIn(0, count - 1)) }; true }
        },
        state, PaddingValues(vertical = ROW * 2), flingBehavior = rememberSnapFlingBehavior(state),
    ) {
        items(count) { at ->
            Box(
                Modifier.fillMaxWidth().height(ROW).graphicsLayer {
                    // Those further from the middle turn away.
                    val far = (at - state.firstVisibleItemIndex - state.firstVisibleItemScrollOffset / ROW.toPx()).coerceIn(-2.5f, 2.5f)
                    rotationX = far * -21
                    alpha = 1 - abs(far) * 0.32f
                    scaleX = 1 - abs(far) * 0.05f
                    scaleY = scaleX
                }.pressable(role = null) { scope.launch { state.animateScrollToItem(at) } },
                if (align == TextAlign.End) Alignment.CenterEnd else if (align == TextAlign.Start) Alignment.CenterStart else Alignment.Center,
            ) { Text(title(at), size = 20.sp, lines = 1, hasEvenDigits = true) }
        }
    }
}

/** The strip in the middle of wheels that stand side by side, where the chosen ones are. */
@Composable
fun WheelStrip(modifier: Modifier = Modifier) = Box(modifier.fillMaxWidth().height(ROW).background(colors.wash, RoundedCornerShape(12.dp)))

private val ROW = 38.dp
