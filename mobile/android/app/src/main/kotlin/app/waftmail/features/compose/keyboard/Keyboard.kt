package app.waftmail.features.compose.keyboard

import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.stores.app
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Room
import app.waftmail.ui.Slide
import app.waftmail.ui.isInFront
import kotlin.math.roundToInt
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * The keyboard and the four panels that take its place. A panel comes up exactly where the keyboard was, as
 * high as it was, and nothing above them moves while the two change places.
 */
@Stable
class Keyboard(private val model: ComposeModel) {
    /** In the order of their buttons. */
    enum class Panel { Format, Attachments, Ai, Insert }

    /** The open panel. */
    var panel by mutableStateOf<Panel?>(null)
        private set

    /** The keyboard is on the screen, or on its way there. */
    var isUp by mutableStateOf(false)
        private set

    /** It has come all the way. */
    private var isThere by mutableStateOf(false)

    /** What the page keeps free for a panel, in pixels, and how high a panel is. */
    val kept = Slide(0f, app.motion)
    var panelHeight by mutableIntStateOf(0)
        private set

    /** One of them is there, or was a moment ago. */
    val isOpen by derivedStateOf { isUp || panel != null || kept.value > 0f }

    /** The page these belong to. */
    private var page: Page? = null

    private class Page(val room: Room, val density: Density, val letGo: () -> Unit)

    /** Closing the panel leaves nothing to type with, as there was nothing before. */
    private var isShownByPanel = false

    /** The display stands half open: what the page is written with lies on the table, and that is never empty. */
    private val hasDesk get() = page?.room?.desk?.let { it > 0.dp } == true

    /** Nobody asked for the panel. It lies on the table because the keyboard does not. */
    private var isOnlyLying = false
    private var hasBeenUp = false

    /** Somebody is in the middle of typing, with a panel in front of the keyboard or not. */
    val isTyping get() = !isShownByPanel

    /** The keyboard was told to go, but the window has not heard of it yet. */
    private var isLeaving = false

    /** How much of the page the keyboard covers. */
    private var covered = 0
    private var waiting: Job? = null

    // Panels

    /** The button of a panel: opens it, or closes it when it is open. */
    fun toggle(new: Panel) = if (panel == new) closePanel() else open(new)

    fun open(new: Panel) {
        if (panel == null) {
            isShownByPanel = model.focus == null
            rise()
        }
        isOnlyLying = false
        panel = new
        // Attachments go with any field. The others are about the text.
        if (new != Panel.Attachments && model.focus != Field.Body) model.editor.host?.focus()
    }

    private fun rise() {
        waiting?.cancel()
        if (isUp) {
            // Behind the keyboard, which then leaves.
            kept.put(covered.toFloat())
            isLeaving = true
            isUp = false
            system?.hide(WindowInsetsCompat.Type.ime())
        }
        fit()
    }

    private fun fit() {
        panelHeight = height.roundToInt()
        kept.go(panelHeight.toFloat())
    }

    /** Puts the first of the panels on the table, if there is nothing. */
    private fun fillDesk() {
        if (!hasDesk || isUp || panel != null) return
        waiting?.cancel()
        isShownByPanel = model.focus == null
        isOnlyLying = true
        kept.put(maxOf(kept.value, covered.toFloat()))
        fit()
        panel = Panel.Format
    }

    /** Goes back to what was there before the panel. */
    fun closePanel() = if (isShownByPanel && !hasDesk) hide() else show()

    /** The keyboard, for the field that is typed in. */
    fun show() {
        isLeaving = false
        if (model.focus == null) model.editor.host?.focus()
        system?.show(WindowInsetsCompat.Type.ime())
        giveWay()
    }

    /** The panel stays behind the keyboard until that is there. None may come, as with a real one. */
    fun giveWay() {
        if (panel == null) return
        panel = null
        isShownByPanel = false
        waiting?.cancel()
        waiting = app.scope.launch {
            withTimeoutOrNull(700) { snapshotFlow { isThere }.first { it } }
            kept.go(0f)
        }
    }

    /** Nothing to type with any more. */
    fun hide() {
        waiting?.cancel()
        panel = null
        isShownByPanel = false
        page?.letGo?.invoke()
        system?.hide(WindowInsetsCompat.Type.ime())
        kept.go(0f)
    }

    /** The page is gone. */
    fun leave() {
        waiting?.cancel()
        panel = null
        isShownByPanel = false
        kept.put(0f)
        page = null
    }

    /** A tap into the text brings the keyboard back, unless it selects something to format. */
    fun didTapText() {
        if (panel != Panel.Format) return
        app.scope.launch {
            delay(320)
            if (panel == Panel.Format && model.editor.start == model.editor.end) show()
        }
    }

    private val system get() = app.activity?.window?.let { WindowCompat.getInsetsController(it, it.decorView) }

    // Height

    /** As high as the keyboard was the last time. Before the first time, as high as it usually is. */
    private val height: Float
        get() {
            val page = page ?: return 0f
            if (hasDesk) return with(page.density) { (page.room.desk - BAR_HEIGHT).toPx() }
            val saved = app.prefs.store.getFloat(page.key, 0f)
            val wanted = if (saved > 0) saved.dp else if (page.room.height < 740.dp) 268.dp else 336.dp
            // On a small display, what is chosen from matters more than the text.
            return with(page.density) { minOf(wanted, page.room.height * if (page.room.height < 330.dp) 0.74f else 0.6f).toPx() }
        }

    /** Every page has its own, and another one when the display is turned or folded. */
    private val Page.key get() = "compose.keyboard.${room.width.value.toInt()}x${room.height.value.toInt()}"

    /** The small bar that goes with a real keyboard says nothing about a panel. */
    private fun remember(height: Int) {
        val page = page ?: return
        val dp = height / page.density.density
        if (dp > 160 && dp < page.room.height.value * 0.6f && dp != app.prefs.store.getFloat(page.key, 0f)) app.prefs.store.edit { putFloat(page.key, dp) }
    }

    /** Follows what the window does with the keyboard, for as long as the page is there. */
    @OptIn(ExperimentalLayoutApi::class)
    @Composable
    fun Follow() {
        val room = LocalRoom.current
        val latest by rememberUpdatedState(room)
        val density = LocalDensity.current
        val fingers = LocalFocusManager.current
        val now = WindowInsets.ime
        val goal = WindowInsets.imeAnimationTarget
        SideEffect {
            val isReshaped = page != null && page?.room?.let { it.height == room.height && it.desk == room.desk } != true
            page = Page(room, density) { fingers.clearFocus() }
            if (isReshaped && panel != null) fit()
        }
        val hasDesk = room.desk > 0.dp
        LaunchedEffect(this, hasDesk) {
            if (!hasDesk) {
                if (isOnlyLying && panel != null) hide()
                return@LaunchedEffect
            }
            // On a new page the keyboard is only just coming.
            if (!hasBeenUp) delay(900)
            fillDesk()
        }
        val front by rememberUpdatedState(isInFront)
        LaunchedEffect(this, density) {
            snapshotFlow { if (front) Triple(goal.getBottom(density), now.getBottom(density), latest.keyboard()) else null }.collect { seen ->
                if (seen != null) return@collect follow(seen.first, seen.second, seen.third)
                // While something covers this page the keyboard is not for it, nor is one that is still leaving afterwards.
                follow(0, 0, 0)
                isLeaving = true
            }
        }
    }

    private fun follow(goal: Int, now: Int, covered: Int) {
        this.covered = covered
        if (goal == 0) isLeaving = false
        isUp = goal > 0 && !isLeaving
        isThere = isUp && now == goal
        if (isUp) giveWay() else if (hasBeenUp && goal == 0) fillDesk()
        if (isUp) hasBeenUp = true
        if (isThere && kept.goal == 0f) remember(covered)
    }

    companion object {
        /** Of the row of tools that stands on them. */
        val BAR_HEIGHT = 64.dp
    }
}
