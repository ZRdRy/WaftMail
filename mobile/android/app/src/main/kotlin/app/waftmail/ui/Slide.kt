package app.waftmail.ui

import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.animate
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** A number that follows the finger, and goes on by itself once it is let go. */
@Stable
class Slide(first: Float, private val scope: CoroutineScope) {
    var value by mutableFloatStateOf(first)
        private set

    /** It is on its way by itself. */
    var isMoving by mutableStateOf(false)
        private set

    /** Where it is, or will be. */
    var goal = first
        private set
    private var journey: Job? = null

    fun put(value: Float) {
        journey?.cancel()
        isMoving = false
        goal = value
        this.value = value
    }

    fun go(to: Float, velocity: Float = 0f, spec: AnimationSpec<Float> = Motion.standard(), then: () -> Unit = {}) {
        journey?.cancel()
        goal = to
        isMoving = true
        journey = scope.launch(start = CoroutineStart.UNDISPATCHED) {
            animate(value, to, velocity, spec) { now, _ -> value = now }
            isMoving = false
            then()
        }
    }
}

@Composable
fun rememberSlide(first: Float = 0f): Slide {
    val scope = rememberCoroutineScope()
    return remember { Slide(first, scope) }
}
