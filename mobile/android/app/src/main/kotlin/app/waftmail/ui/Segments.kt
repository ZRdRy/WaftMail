package app.waftmail.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt

/** A few choices beside each other, one of which is on. A finger may slide along them as well. */
@Composable
fun Segments(titles: List<String>, selected: Int, modifier: Modifier = Modifier.fillMaxWidth(), onChange: (Int) -> Unit) {
    val place = animateFloatAsState(selected.toFloat(), Motion.spring(0.3, 0.88f))
    val now by rememberUpdatedState(selected)
    val change by rememberUpdatedState(onChange)
    fun choose(at: Int) {
        if (at == now || at !in titles.indices) return
        Haptic.tick()
        change(at)
    }
    Box(
        modifier.background(colors.wash2, CircleShape).pointerInput(titles.size) {
            detectHorizontalDragGestures { change, _ ->
                change.consume()
                choose((change.position.x / size.width * titles.size).toInt().coerceIn(titles.indices))
            }
        }.padding(2.dp),
    ) {
        // The one that is on, below the words. It is as high as they are.
        Box(
            Modifier.matchParentSize().layout { thumb, constraints ->
                val width = constraints.maxWidth / titles.size
                val placed = thumb.measure(Constraints.fixed(width, constraints.maxHeight))
                layout(constraints.maxWidth, constraints.maxHeight) { placed.place((place.value * width).roundToInt(), 0) }
            }.shadow(2.dp, CircleShape, ambientColor = colors.shade, spotColor = colors.shade).background(colors.pick(0xffffffff, 0xff5b5f68), CircleShape),
        )
        Row(Modifier.fillMaxWidth().selectableGroup(), Arrangement.Start) {
            titles.forEachIndexed { at, title ->
                Box(
                    Modifier.weight(1f).selectable(at == selected, null, null, role = Role.RadioButton) { choose(at) }.heightIn(min = 34.dp).padding(horizontal = 6.dp, vertical = 5.dp),
                    Alignment.Center,
                ) { Text(title, size = 14.5.sp, weight = if (at == selected) Semibold else Medium, lines = 2, align = TextAlign.Center) }
            }
        }
    }
}
