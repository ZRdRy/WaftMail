package app.waftmail.measure

import androidx.benchmark.macro.junit4.BaselineProfileRule
import org.junit.Rule
import org.junit.Test

/** Walks through the app and writes down what Android should compile when it installs it. */
class Profile {
    @get:Rule val rule = BaselineProfileRule()

    /** What the app needs to show the inbox: it also comes first in the package. */
    @Test fun start() = rule.collect(packageName = WAFT, includeInStartupProfile = true, maxIterations = 6) {
        startActivityAndWait(scene("inbox"))
        await("周五评审的材料")
    }

    /** What is done in it every day. */
    @Test fun day() = rule.collect(packageName = WAFT, maxIterations = 4) {
        startActivityAndWait(scene("inbox"))
        await("周五评审的材料")
        scroll(2)
        tap("周五评审的材料")
        await("三楼会议室")
        scroll(1)
        device.pressBack()
        device.waitForIdle()
        for (page in listOf("boxes", "search", "compose", "todo", "settings", "flow", "snooze")) {
            startActivityAndWait(scene(page))
            Thread.sleep(1_500)
            scroll(1)
        }
    }
}
