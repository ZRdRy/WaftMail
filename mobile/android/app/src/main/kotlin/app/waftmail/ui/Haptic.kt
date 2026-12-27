package app.waftmail.ui

import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.View
import java.lang.ref.WeakReference

/** What the hand feels. The phone's own settings decide whether it does. */
object Haptic {
    private var view = WeakReference<View>(null)

    fun attach(view: View) {
        this.view = WeakReference(view)
    }

    fun tap() = play(HapticFeedbackConstants.VIRTUAL_KEY)
    fun tick() = play(if (Build.VERSION.SDK_INT >= 34) HapticFeedbackConstants.SEGMENT_TICK else HapticFeedbackConstants.CLOCK_TICK)

    /** A swipe or a pull has come so far that it does what it says; and back again. */
    fun reached() = play(if (Build.VERSION.SDK_INT >= 34) HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE else HapticFeedbackConstants.CLOCK_TICK)
    fun receded() = play(if (Build.VERSION.SDK_INT >= 34) HapticFeedbackConstants.GESTURE_THRESHOLD_DEACTIVATE else HapticFeedbackConstants.CLOCK_TICK)
    fun hold() = play(HapticFeedbackConstants.LONG_PRESS)
    fun success() = play(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.VIRTUAL_KEY)
    fun warning() = play(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS)

    private fun play(kind: Int) {
        view.get()?.performHapticFeedback(kind)
    }
}
