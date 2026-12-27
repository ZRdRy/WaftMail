package app.waftmail.measure

import androidx.benchmark.macro.BaselineProfileMode
import androidx.benchmark.macro.CompilationMode
import androidx.benchmark.macro.ExperimentalMetricApi
import androidx.benchmark.macro.FrameTimingMetric
import androidx.benchmark.macro.MacrobenchmarkScope
import androidx.benchmark.macro.MemoryUsageMetric
import androidx.benchmark.macro.StartupMode
import androidx.benchmark.macro.StartupTimingMetric
import androidx.benchmark.macro.junit4.MacrobenchmarkRule
import org.junit.Rule
import org.junit.Test

/** How long the reader waits for the inbox, and whether pages keep up with the finger. */
@OptIn(ExperimentalMetricApi::class)
class Speed {
    @get:Rule val rule = MacrobenchmarkRule()

    /** As the app is just after it was installed. */
    @Test fun firstStart() = start(CompilationMode.None())

    /** With the profile that comes with the app. */
    @Test fun start() = start(CompilationMode.Partial(BaselineProfileMode.Require))

    private fun start(mode: CompilationMode) = rule.measureRepeated(
        packageName = WAFT,
        metrics = listOf(StartupTimingMetric(), MemoryUsageMetric(MemoryUsageMetric.Mode.Last)),
        compilationMode = mode,
        startupMode = StartupMode.COLD,
        iterations = 8,
    ) {
        startActivityAndWait(scene("inbox"))
        await("周五评审的材料")
    }

    @Test fun scrollInbox() = frames({ startActivityAndWait(scene("inbox")); await("周五评审的材料") }) { scroll() }

    @Test fun openLetter() = frames({ startActivityAndWait(scene("inbox")); await("周五评审的材料") }) {
        repeat(3) {
            tap("周五评审的材料")
            await("三楼会议室")
            device.pressBack()
            device.waitForIdle()
        }
    }

    private fun frames(before: MacrobenchmarkScope.() -> Unit, act: MacrobenchmarkScope.() -> Unit) = rule.measureRepeated(
        packageName = WAFT,
        metrics = listOf(FrameTimingMetric()),
        compilationMode = CompilationMode.Partial(BaselineProfileMode.Require),
        iterations = 4,
        setupBlock = before,
        measureBlock = act,
    )
}
