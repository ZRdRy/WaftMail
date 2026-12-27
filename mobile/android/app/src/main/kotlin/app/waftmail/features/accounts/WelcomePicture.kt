package app.waftmail.features.accounts

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.EaseInOut
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathMeasure
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.ui.Drift
import app.waftmail.ui.Envelope
import app.waftmail.ui.colors

/** The blue of Waft's icon. */
@Composable
fun Modifier.welcomeSky(): Modifier {
    val palette = colors
    return drawWithCache {
        val blue = Brush.verticalGradient(
            0f to palette.pick(0xff01aefb, 0xff123a94), 0.48f to palette.pick(0xff0b7cf6, 0xff0b1d55), 1f to palette.pick(0xff0033e9, 0xff050a22),
        )
        onDrawBehind { drawRect(blue) }
    }
}

/**
 * The envelope with the name below it, which the launch screen does not have. They are a drawing, and stay as they
 * are when the text of the phone grows. [flight]: how far the envelope has left.
 */
@Composable
fun WelcomeMark(isPaused: Boolean, isNamed: Boolean, flight: () -> Float) = Column(verticalArrangement = Arrangement.spacedBy(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    Envelope(
        Modifier.graphicsLayer {
            val gone = flight()
            scaleX = 1 - 0.4f * gone
            scaleY = scaleX
            rotationZ = -20 * gone
            translationX = 330.dp.toPx() * gone
            translationY = -300.dp.toPx() * gone
        },
        width = 232.dp, drift = Drift.Floating, paper = colors.pick(0xffffffff, 0xffdfe9ff), wind = Color.White.copy(alpha = 0.92f), isPaused = isPaused,
    )
    val name by animateFloatAsState(if (isNamed) 1f else 0f, tween(500))
    Image(
        painterResource(R.drawable.name), "Waft",
        // Leaning, it reaches further to the right.
        Modifier.graphicsLayer { alpha = name }.offset(x = 3.3.dp).padding(top = 13.dp, bottom = 10.3.dp).size(112.dp, 38.7.dp).semantics { heading() },
    )
}

/** Strokes of wind across the whole window, which slowly draw on. */
@Composable
fun WelcomeWind(isBlowing: Boolean) = AnimatedVisibility(isBlowing, enter = fadeIn(tween(800, easing = EaseOut)), exit = fadeOut(tween(300, easing = EaseOut))) {
    val time = rememberInfiniteTransition()
    val ways = listOf(7_000, 9_000).map { time.animateFloat(930f, 780f, infiniteRepeatable(tween(it, easing = EaseInOut), RepeatMode.Reverse)) }
    Spacer(Modifier.fillMaxSize().graphicsLayer().drawWithCache {
        val gusts = Gusts.map { gust ->
            val (x, y) = size.width / 402 to size.height / 874
            val path = Path().apply {
                moveTo(gust[0] * x, gust[1] * y)
                for (at in 2 until gust.size step 6) cubicTo(gust[at] * x, gust[at + 1] * y, gust[at + 2] * x, gust[at + 3] * y, gust[at + 4] * x, gust[at + 5] * y)
            }
            PathMeasure().apply { setPath(path, false) }
        }
        val seen = Path()
        val stroke = Stroke(1.5.dp.toPx(), cap = StrokeCap.Round)
        onDrawBehind {
            gusts.forEachIndexed { at, gust ->
                seen.rewind()
                // As much of it is seen as is not, one after the other.
                var from = STROKE.dp.toPx() * 2 - ways[at % 2].value.dp.toPx()
                while (from < gust.length) {
                    gust.getSegment(maxOf(0f, from), from + STROKE.dp.toPx(), seen, true)
                    from += STROKE.dp.toPx() * 2
                }
                drawPath(seen, Color.White, 0.34f, stroke)
            }
        }
    })
}

private const val STROKE = 420

/** A start and curves, in a space of 402 × 874. */
private val Gusts = listOf(
    floatArrayOf(-20f, 210f, 70f, 170f, 160f, 178f, 240f, 196f, 320f, 214f, 360f, 206f, 430f, 176f),
    floatArrayOf(-30f, 300f, 50f, 278f, 120f, 286f, 184f, 298f),
    floatArrayOf(190f, 640f, 270f, 614f, 340f, 618f, 422f, 594f),
    floatArrayOf(-20f, 720f, 100f, 750f, 200f, 728f, 280f, 706f),
    floatArrayOf(250f, 120f, 310f, 102f, 360f, 108f, 420f, 96f),
)
