package app.waftmail.ui

import android.animation.ValueAnimator
import android.content.Context
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.Build
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import kotlinx.coroutines.awaitCancellation

/**
 * How far the display is folded open: 0 closed, 1 flat, which it always is where nothing folds. For
 * effects only, never for where things are. It begins shut and follows from there. The hinge is heard
 * only while something asks, and the app is in view.
 */
@Composable
fun rememberOpenness(): State<Float> {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val folds = LocalFolds.current.isNotEmpty() && ValueAnimator.areAnimatorsEnabled()
    val openness by produceState(if (folds) 0f else 1f, folds, owner) {
        value = if (folds) value else 1f
        if (folds) owner.repeatOnLifecycle(Lifecycle.State.STARTED) { hearHinge(context) { value = (it / 180).coerceIn(0f, 1f) } }
    }
    return animateFloatAsState(openness, Motion.spring(0.7))
}

/** Tells the angle now, and whenever it changes. Without a sensor for it the display counts as flat. */
private suspend fun hearHinge(context: Context, tell: (Float) -> Unit) {
    val sensors = context.getSystemService(SensorManager::class.java)
    val hinge = if (Build.VERSION.SDK_INT >= 30) sensors.getDefaultSensor(Sensor.TYPE_HINGE_ANGLE) else null
    if (hinge == null) return tell(180f)
    val listener = object : SensorEventListener {
        override fun onSensorChanged(event: SensorEvent) = tell(event.values[0])
        override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) {}
    }
    sensors.registerListener(listener, hinge, SensorManager.SENSOR_DELAY_UI)
    try {
        awaitCancellation()
    } finally {
        sensors.unregisterListener(listener)
    }
}
