package app.waftmail.shell

import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.toComposeRect
import androidx.compose.ui.node.RootForTest
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.semantics.semantics
import app.waftmail.stores.app
import kotlin.math.abs
import kotlinx.coroutines.delay

// A screen reader stands on one thing. Once that is covered or gone, it would by itself go on anywhere: in the middle of
// the letter that was opened, or at the top of the list, from where mail was archived or a letter closed. So it is led to
// the title of what opens, back to where it was, and to what takes the place of what is gone.

private val Name = SemanticsPropertyKey<Any>("Name")

/** What [LeadsScreenReader] knows a page, a sheet or a layer by. */
fun Modifier.named(name: Any?) = if (name == null) this else semantics { this[Name] = name }

/** [names]: of all that is open, in the order it was opened. A page that goes on to the next letter has another name then. */
@Composable
fun LeadsScreenReader(names: () -> List<Any>) {
    val open = names()
    val view = LocalView.current
    val guide = remember(view) { Guide(view) }
    DisposableEffect(guide) {
        val parent = view.parent as View
        parent.accessibilityDelegate = guide
        onDispose { parent.accessibilityDelegate = null }
    }
    LaunchedEffect(guide, open) { guide.follow(open) }
}

/** In milliseconds. */
private val Waits = listOf<Long>(400) + List(12) { 100 }

/** Hears of what the [view] tells a screen reader. */
private class Guide(private val view: View) : View.AccessibilityDelegate() {
    private val readers = app.context.getSystemService(AccessibilityManager::class.java)
    private var open = emptyList<Any>()

    /** What the reader stands on: its [place] in the window, and the name of what it is part of. */
    private class Stand(val id: Int, val place: Rect, val name: Any?)

    /** `null`: on something in a view of its own, such as the words of a letter. */
    private var stand: Stand? = null

    /** Where it stood when each of these was opened. */
    private val origins = HashMap<Any, Stand>()
    private var isLeading = false

    /** A finger looks for something, or what the reader stands on has been scrolled. */
    private var isMoved = false

    override fun onRequestSendAccessibilityEvent(host: ViewGroup, child: View, event: AccessibilityEvent): Boolean {
        when (event.eventType) {
            AccessibilityEvent.TYPE_VIEW_HOVER_ENTER, AccessibilityEvent.TYPE_VIEW_SCROLLED -> isMoved = true
            AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUSED -> {
                val last = stand
                stand = stands()
                if (last != null && !isLeading && !isMoved && told(last.id) == null) view.post { nearest(last.place)?.let(::lead) }
                isMoved = false
            }
            else -> Unit
        }
        return super.onRequestSendAccessibilityEvent(host, child, event)
    }

    /** [now]: the names of what is open now. */
    suspend fun follow(now: List<Any>) {
        val gone = open - now.toSet()
        val new = now.lastOrNull()?.takeIf { it !in open }
        val stood = stand?.takeIf { it.name !in gone }
        val back = stood ?: gone.firstNotNullOfOrNull(origins::get)
        gone.forEach(origins::remove)
        if (new != null && back != null) origins[new] = back
        open = now
        if (new == null && (gone.isEmpty() || stood != null)) return
        isLeading = true
        try {
            // Until nothing moves any more, and what was opened knows its title.
            for (wait in Waits) {
                delay(wait)
                if (!readers.isTouchExplorationEnabled || if (new == null && back != null) leadBack(back) else leadToTitle()) return
            }
        } finally {
            isLeading = false
        }
    }

    // These return whether it is there, or needs no help.

    private fun leadBack(to: Stand): Boolean = !isSomethingLeaving && (all(root).find { it.id == to.id && told(it.id) != null } ?: nearest(to.place))?.let(::lead) == true

    private fun leadToTitle(): Boolean {
        if (isSomethingLeaving) return false
        val inFront = all(open.lastOrNull()?.let(::find) ?: root)
        // It follows a cursor by itself, and it goes to what has a name of its own.
        if (view.findFocus()?.onCheckIsTextEditor() == true || inFront.any { SemanticsProperties.PaneTitle in it.config }) return true
        return inFront.filter { SemanticsProperties.Heading in it.config }.minByOrNull { it.boundsInRoot.top }?.let(::lead) == true
    }

    private fun lead(to: SemanticsNode): Boolean =
        told(to.id)?.isAccessibilityFocused == true || view.accessibilityNodeProvider.performAction(to.id, AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS, null)

    private fun stands(): Stand? {
        val on = android.graphics.Rect()
        view.accessibilityNodeProvider.findFocus(AccessibilityNodeInfo.FOCUS_ACCESSIBILITY)?.getBoundsInScreen(on) ?: return null
        val corner = IntArray(2).also(view::getLocationOnScreen)
        val place = on.toComposeRect().translate(-corner[0].toFloat(), -corner[1].toFloat())
        return Stand(nearest(place)?.id ?: return null, place, open.lastOrNull { find(it)?.boundsInRoot?.contains(place.center) == true })
    }

    /** What is there, and about as large: another row, rather than a bar in front of it. */
    private fun nearest(place: Rect) = all(root)
        .filter { SemanticsProperties.Text in it.config || SemanticsProperties.ContentDescription in it.config || SemanticsActions.OnClick in it.config }
        .sortedBy { it.touchBoundsInRoot.let { at -> abs(at.left - place.left) + abs(at.top - place.top) + abs(at.right - place.right) + abs(at.bottom - place.bottom) } }
        .firstOrNull { told(it.id) != null }

    /** What the reader is told of this. `null`: it is covered or gone. */
    private fun told(id: Int): AccessibilityNodeInfo? = view.accessibilityNodeProvider.createAccessibilityNodeInfo(id)

    /** Of what Compose tells a screen reader. It calls the view that for the sake of tests, but there is no other way to it. */
    private val root get() = (view as RootForTest).semanticsOwner.rootSemanticsNode
    private fun find(name: Any) = all(root).firstOrNull { it.config.getOrNull(Name) == name }

    /** It still covers what was below it. */
    private val isSomethingLeaving get() = all(root).any { node -> node.config.getOrNull(Name)?.let { it !in open } == true }

    /** The [node] and all that is in it, but nothing that is out of sight or hidden from a reader. */
    private fun all(node: SemanticsNode): Sequence<SemanticsNode> = sequence {
        if (!node.layoutInfo.isPlaced || SemanticsProperties.HideFromAccessibility in node.config) return@sequence
        if (!node.boundsInRoot.isEmpty) yield(node)
        for (child in node.children) yieldAll(all(child))
    }
}
