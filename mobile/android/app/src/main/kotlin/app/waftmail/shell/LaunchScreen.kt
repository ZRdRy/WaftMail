package app.waftmail.shell

import android.animation.ValueAnimator
import android.view.View
import android.view.animation.PathInterpolator
import android.window.SplashScreenView
import androidx.annotation.RequiresApi
import app.waftmail.stores.app
import app.waftmail.ui.Motion
import app.waftmail.ui.SystemBars
import kotlin.math.exp

/**
 * While the app starts, the system shows Waft's sky with its envelope. Once the first page is there, the envelope
 * flies off and the sky follows it. Without a mailbox the sky stays: the welcome page goes on with it.
 */
@RequiresApi(31)
fun leaveLaunchScreen(sky: SplashScreenView) {
    val envelope = sky.iconView
    if (app.accounts.isEmpty() || envelope == null || !ValueAnimator.areAnimatorsEnabled()) {
        sky.animate().alpha(0f).setDuration(Motion.LAUNCH_SCREEN_FADES).withEndAction(sky::remove)
        return
    }
    SystemBars.areOnBlack = true
    // The page below has just been drawn for the first time, and what follows that would hold up the motion.
    sky.postDelayed({ flyOff(sky, envelope) }, 40)
}

@RequiresApi(31)
private fun flyOff(sky: SplashScreenView, envelope: View) {
    val dp = sky.resources.displayMetrics.density
    envelope.animate().translationX(330 * dp).translationY(-300 * dp).rotation(-20f).scaleX(0.6f).scaleY(0.6f)
        .setDuration(450).setInterpolator(PathInterpolator(0.3f, 0f, 0.8f, 0.5f))
    // Far enough that it is still quick when its lower edge leaves the window. A spring that does not swing.
    sky.animate().translationY(-1.2f * sky.height).setStartDelay(120).setDuration(900)
        .setInterpolator { time -> (9.4f * time).let { 1 - (1 + it) * exp(-it) } }
        .setUpdateListener { if (sky.translationY < -0.8f * sky.height) SystemBars.areOnBlack = false }
        .withEndAction(sky::remove)
}
