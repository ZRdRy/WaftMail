package app.waftmail.measure

import android.content.Intent
import android.net.Uri
import androidx.benchmark.macro.MacrobenchmarkScope
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2

/** The app with its fictional mailbox. */
internal const val WAFT = "app.waftmail.android.measured"

internal fun scene(name: String): Intent = Intent(Intent.ACTION_MAIN)
    .setClassName(WAFT, "app.waftmail.MainActivity")
    .setData(Uri.parse("waft-demo://$name"))
    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)

/** Waits for something that shows [words] or is read out with them. */
internal fun UiDevice.await(words: String): UiObject2 = checkNotNull(
    wait({ it.findObject(By.textContains(words)) ?: it.findObject(By.descContains(words)) }, 10_000),
) { "$words did not come" }

internal fun MacrobenchmarkScope.await(words: String) = device.await(words)

internal fun MacrobenchmarkScope.tap(words: String) {
    await(words).click()
    device.waitForIdle()
}

/** Throws the page up and down with a finger, at the side the thumb is on. */
internal fun MacrobenchmarkScope.scroll(times: Int = 3) {
    val x = device.displayWidth / 4
    val high = device.displayHeight / 4
    val low = device.displayHeight * 3 / 4
    repeat(times) {
        device.swipe(x, low, x, high, 8)
        Thread.sleep(500)
    }
    repeat(times) {
        device.swipe(x, high, x, low, 8)
        Thread.sleep(500)
    }
}
