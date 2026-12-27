package app.waftmail.shell

import android.view.KeyEvent
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.FocusRequesterModifierNode
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.focus.requestFocus
import androidx.compose.ui.platform.LocalFocusManager
import app.waftmail.mail.PhotoViewer
import app.waftmail.stores.app
import app.waftmail.ui.focusedButton
import app.waftmail.ui.menus

// The pages, what is in front of them, a photo, a menu and a question stand on each other. The keys of a keyboard reach
// the topmost of them, and what is behind it cannot have the focus.

/** What names the topmost. `null`: the pages are, with nothing in front of them. */
private val top: Any? get() = app.toasts.question ?: menus.open ?: PhotoViewer.showing ?: app.router.front.lastOrNull()?.key

private val entrances = HashMap<Any, Entrance>()

/** Of the layer that has the focus. */
private var focused: Entrance? = null

/** What had it before the layers above came. */
private val before = ArrayList<FocusRequesterModifierNode>()

private val Arrows = setOf(KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT)

/** Those that press what has the focus. */
val Presses = setOf(KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_DPAD_CENTER)

/** The way into a layer. */
class Entrance(private val focus: FocusManager) {
    val requester = FocusRequester()

    /** The layer has the focus itself, but only to pass it on. */
    var isPassing = false
        private set

    /** Tab comes to the first thing in it, or backwards to the last. Any other [key] begins at the top, where that may be a different one. */
    fun enter(key: KeyEvent): Boolean {
        if (key.keyCode != KeyEvent.KEYCODE_TAB) return requester.requestFocus()
        isPassing = true
        val isIn = requester.requestFocus()
        isPassing = false
        return isIn && focus.moveFocus(if (key.isShiftPressed) FocusDirection.Previous else FocusDirection.Next)
    }
}

/** A [key] that looks for something to press brings the focus to the topmost, if it is not there yet. */
fun reachesTop(key: KeyEvent, focus: FocusManager): Boolean {
    if (key.action != KeyEvent.ACTION_DOWN || key.isCommand) return false
    val isArrow = key.keyCode in Arrows
    val entrance = top?.let { entrances[it] ?: return false }
    if (focused != null && (entrance == null || entrance === focused)) return false
    // Before the focus is there, up and down scroll a letter.
    if (isArrow && Commands.run(key)) return true
    if (entrance == null) return isArrow && focus.moveFocus(FocusDirection.Enter)
    // With the focus nowhere, a space still turns the page.
    val presses = key.keyCode in Presses && (focused != null || key.keyCode != KeyEvent.KEYCODE_SPACE)
    if (!isArrow && key.keyCode != KeyEvent.KEYCODE_TAB && !presses) return false
    val button = focusedButton
    return entrance.enter(key).also { if (it && button != null) before += button }
}

/** There is nothing more to go to with this [key]. The system would look on, also behind what is in front. */
fun staysInFront(key: KeyEvent): Boolean {
    if (key.isCommand) return false
    if (key.keyCode in Arrows) return true
    // After the last button comes the first one.
    val entrance = entrances[top ?: return false]
    return key.keyCode == KeyEvent.KEYCODE_TAB && entrance?.enter(key) == true
}

private val KeyEvent.isCommand get() = isCtrlPressed || isAltPressed || isMetaPressed

/** Once a layer is gone, what opened it has the focus again. */
fun comesBack(): Boolean {
    while (before.isNotEmpty()) before.removeAt(before.lastIndex).let { if (it.node.isAttached && it.requestFocus()) return true }
    return false
}

/** The layer that [name] stands for. Without a name it belongs to the pages. */
@Composable
fun Modifier.layer(name: Any?, entrance: Entrance = LocalFocusManager.current.let { remember(it) { Entrance(it) } }): Modifier {
    DisposableEffect(name) {
        if (name != null) entrances[name] = entrance
        onDispose { if (name != null) entrances -= name }
    }
    // One that goes with the focus in it is not told that it lost it.
    DisposableEffect(entrance) { onDispose { if (focused === entrance) focused = null } }
    return focusRequester(entrance.requester).onFocusChanged { if (it.hasFocus) focused = entrance else if (focused === entrance) focused = null }
        .focusProperties {
            canFocus = entrance.isPassing
            onEnter = { if (top != name) cancelFocusChange() }
        }.focusTarget()
}

/** One above the pages, while there is a [name] for it. */
@Composable
fun Layer(name: () -> Any?, content: @Composable () -> Unit) {
    val current = name()
    val focus = LocalFocusManager.current
    val entrance = remember(focus) { Entrance(focus) }
    // While it leaves, no key presses anything in it again.
    LaunchedEffect(current) { if (current == null && focused === entrance && !comesBack()) focus.clearFocus() }
    Box(Modifier.layer(current, entrance).named(current)) { content() }
}

/**
 * Has the focus whenever nothing else does. Otherwise the first key of a keyboard would give it to the first button
 * of the page, and a space, which turns a page, would press that.
 */
@Composable
fun Modifier.keepsFocus(): Modifier {
    val focus = remember { FocusRequester() }
    var isAnywhere by remember { mutableStateOf(false) }
    var isElsewhere by remember { mutableStateOf(false) }
    LaunchedEffect(isAnywhere) { if (!isAnywhere && !comesBack()) focus.requestFocus() }
    return focusRequester(focus).onFocusChanged {
        isAnywhere = it.hasFocus
        isElsewhere = it.hasFocus && !it.isFocused
        // Else the key for going back would first only bring it here.
    }.focusProperties { canFocus = !isElsewhere }.focusTarget()
}
