package app.waftmail.measure

import android.app.UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS
import android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK
import android.view.accessibility.AccessibilityNodeInfo.FOCUS_ACCESSIBILITY
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.Configurator
import androidx.test.uiautomator.UiDevice
import org.junit.After
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test

/**
 * What TalkBack finds. Compose tells nothing to a test that only pretends to be a screen reader, so this turns on the
 * real one. While that is on, UiAutomator does not look into web views.
 */
class Reader {
    private val test = InstrumentationRegistry.getInstrumentation()
    private val readers = test.context.getSystemService(AccessibilityManager::class.java)
    private val screen = test.getUiAutomation(FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
    private val device by lazy {
        Configurator.getInstance().uiAutomationFlags = FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES
        UiDevice.getInstance(test)
    }
    private val setBefore by lazy { device.executeShellCommand("settings get secure $SERVICES").trim() }

    @Before fun start() {
        assumeTrue("TalkBack is not on this device", TALKBACK in device.executeShellCommand("pm list packages"))
        if (TALKBACK !in setBefore) device.executeShellCommand("settings put secure $SERVICES $TALKBACK/$TALKBACK.TalkBackService")
        await("TalkBack") { readers.isTouchExplorationEnabled }
        device.executeShellCommand("am start -W -S -n $WAFT/app.waftmail.MainActivity -d waft-demo://inbox")
        await("the title of the list") { on?.isHeading == true }
    }

    @After fun end() {
        if (TALKBACK in setBefore) return
        device.executeShellCommand(if (setBefore == "null") "settings delete secure $SERVICES" else "settings put secure $SERVICES $setBefore")
        await("the end of TalkBack") { !readers.isTouchExplorationEnabled }
    }

    /** Web views before version 150 lost the words of one letter in three, after the first ten. */
    @Test fun everyLetterHasWords() = repeat(30) {
        device.await("周五评审的材料").click()
        await("the words of the letter") { all(screen.rootInActiveWindow).any { "三楼会议室" in (it.text ?: "") } }
        device.pressBack()
        device.waitForIdle()
    }

    @Test fun placeIsKept() {
        val row = all(screen.rootInActiveWindow).first { it.isClickable && "Lars Eriksson" in words(it) }
        row.performAction(ACTION_ACCESSIBILITY_FOCUS)
        await("the row") { "Lars Eriksson" in words(on) }
        row.performAction(ACTION_CLICK)
        await("the title of the letter") { words(on) == "Re: Notes on the spring issue" }
        device.pressBack()
        await("the row that was opened") { "Lars Eriksson" in words(on) }

        // As from TalkBack's menu, in the language of the device.
        val archive = checkNotNull(on).actionList.first { it.label in listOf("归档", "Archive") }
        on?.performAction(archive.id)
        await("the row that came in its place") { "飞鸟物流" in words(on) }
    }

    /** On a phone the original is out of view, and the paragraphs of its translation are level with it all the same. */
    @Test fun translationIsWhole() {
        val language = "cmd locale set-app-locales $WAFT --user 0 --locales"
        device.executeShellCommand("$language zh-CN")
        try {
            repeat(12) {
                device.executeShellCommand("am start -W -S -n $WAFT/app.waftmail.MainActivity -d waft-demo://bilingual-letter")
                await("the end of the translation") { all(screen.rootInActiveWindow).any { "封面" in (it.text ?: "") && it.isVisibleToUser } }
            }
        } finally {
            device.executeShellCommand("$language ''")
        }
    }

    /** What TalkBack stands on. */
    private val on: AccessibilityNodeInfo? get() = screen.findFocus(FOCUS_ACCESSIBILITY)

    private fun await(what: String, isThere: () -> Boolean) =
        check(device.wait({ isThere() }, 10_000) == true) { "$what did not come. TalkBack is on: ${words(on)}" }

    private fun words(node: AccessibilityNodeInfo?) = all(node).mapNotNull { it.contentDescription ?: it.text }.joinToString(" ")

    private fun all(node: AccessibilityNodeInfo?): Sequence<AccessibilityNodeInfo> = sequence {
        if (node == null) return@sequence
        yield(node)
        for (i in 0 until node.childCount) yieldAll(all(node.getChild(i)))
    }

    private companion object {
        const val TALKBACK = "com.google.android.marvin.talkback"
        const val SERVICES = "enabled_accessibility_services"
    }
}
