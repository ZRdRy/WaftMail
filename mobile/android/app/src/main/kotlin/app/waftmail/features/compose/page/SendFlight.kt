package app.waftmail.features.compose.page

import android.animation.ValueAnimator
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import app.waftmail.stores.app
import app.waftmail.ui.Envelope
import app.waftmail.ui.Motion
import app.waftmail.ui.WaftTheme
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

/** The letter that flies off when a message is sent, in front of everything on the screen. */
object SendFlight {
    fun fly() {
        val activity = app.activity ?: return
        if (!ValueAnimator.areAnimatorsEnabled()) return
        val sky = ComposeView(activity)
        sky.setContent { WaftTheme { FlyingLetter { (sky.parent as? ViewGroup)?.removeView(sky) } } }
        activity.addContentView(sky, LayoutParams(MATCH_PARENT, MATCH_PARENT))
    }
}

/** From the middle of the screen past its upper right corner, smaller and tilting on the way. */
@Composable
private fun FlyingLetter(onEnd: () -> Unit) {
    val way = remember { Animatable(0f) }
    LaunchedEffect(Unit) {
        delay(90)
        way.animateTo(1f, Motion.spring(0.9, 1f, 0.002f))
        // Not in the middle of a frame: its own view goes with it.
        delay(1)
        onEnd()
    }
    Envelope(
        Modifier.fillMaxSize().layout { letter, constraints ->
            val placed = letter.measure(constraints.copy(minWidth = 0, minHeight = 0))
            layout(constraints.maxWidth, constraints.maxHeight) {
                val part = way.value
                val x = lerp(constraints.maxWidth / 2f, constraints.maxWidth + 112.dp.toPx(), part * part)
                val y = lerp(constraints.maxHeight * 0.42f + 41.dp.toPx(), 81.dp.toPx(), part)
                placed.placeWithLayer((x - placed.width / 2f).roundToInt(), (y - placed.height / 2f).roundToInt()) {
                    scaleX = lerp(1f, 0.5f, part)
                    scaleY = scaleX
                    rotationZ = -16 * part
                    alpha = minOf(1f, part * 16)
                }
            }
        },
    )
}
