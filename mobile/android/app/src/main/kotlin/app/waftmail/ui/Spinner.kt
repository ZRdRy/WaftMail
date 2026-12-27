package app.waftmail.ui

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** Something takes a moment. */
@Composable
fun Spinner(size: Dp = 22.dp, color: Color = colors.ink3, modifier: Modifier = Modifier) {
    val turn = rememberInfiniteTransition().animateFloat(0f, 360f, infiniteRepeatable(tween(850, easing = LinearEasing)))
    Canvas(modifier.size(size).semantics { progressBarRangeInfo = ProgressBarRangeInfo.Indeterminate }) {
        val line = size.toPx() * 0.11f
        val inset = line / 2 + size.toPx() * 0.04f
        val room = Size(this.size.width - 2 * inset, this.size.height - 2 * inset)
        val stroke = Stroke(line, cap = StrokeCap.Round)
        drawArc(color, 0f, 360f, false, Offset(inset, inset), room, alpha = 0.18f, style = stroke)
        rotate(turn.value) { drawArc(color, 0f, 84f, false, Offset(inset, inset), room, style = stroke) }
    }
}
