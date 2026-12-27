package app.waftmail.ui

import android.view.KeyEvent
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import app.waftmail.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * The keys of a hardware keyboard. The single letters are those of the desktop app and work as long as
 * nothing is being typed. Together with Ctrl they are the usual ones of mail programs.
 */
enum class Shortcut(val letter: Char? = null, val key: Int = 0, val isShifted: Boolean = false, val isPlain: Boolean = false) {
    Page(key = KeyEvent.KEYCODE_SPACE, isPlain = true), PageBack(key = KeyEvent.KEYCODE_SPACE, isShifted = true, isPlain = true),
    LineDown(key = KeyEvent.KEYCODE_DPAD_DOWN, isPlain = true), LineUp(key = KeyEvent.KEYCODE_DPAD_UP, isPlain = true),
    Down(key = KeyEvent.KEYCODE_PAGE_DOWN, isPlain = true), Up(key = KeyEvent.KEYCODE_PAGE_UP, isPlain = true),
    Top(key = KeyEvent.KEYCODE_MOVE_HOME, isPlain = true), Bottom(key = KeyEvent.KEYCODE_MOVE_END, isPlain = true),
    Next('j', KeyEvent.KEYCODE_DPAD_DOWN), Previous('k', KeyEvent.KEYCODE_DPAD_UP), Archive('e'), Snooze('h'), Unread('u', KeyEvent.KEYCODE_U, true),
    Star('s', KeyEvent.KEYCODE_L, true), Translate('t'), Reply('r', KeyEvent.KEYCODE_R), ReplyAll('a', KeyEvent.KEYCODE_R, true),
    Forward('f', KeyEvent.KEYCODE_F, true), AiReply('g'), Trash('#', KeyEvent.KEYCODE_DEL), Compose('c', KeyEvent.KEYCODE_N),
    Search(key = KeyEvent.KEYCODE_K), Spam(key = KeyEvent.KEYCODE_J, isShifted = true), Find(key = KeyEvent.KEYCODE_F),
    Send(key = KeyEvent.KEYCODE_ENTER), Receive(key = KeyEvent.KEYCODE_N, isShifted = true), Settings(key = KeyEvent.KEYCODE_COMMA),
    Inbox(key = KeyEvent.KEYCODE_1), Starred(key = KeyEvent.KEYCODE_2), Later(key = KeyEvent.KEYCODE_3), Todos(key = KeyEvent.KEYCODE_4);

    companion object {
        /** The one a key stands for, if any. Held down, only those that scroll go on. */
        fun of(event: KeyEvent): Shortcut? {
            if (event.isAltPressed || event.isMetaPressed) return null
            entries.firstOrNull { it.key == event.keyCode && it.key != 0 && it.isShifted == event.isShiftPressed && it.isPlain != event.isCtrlPressed }
                ?.let { return if (event.repeatCount == 0 || it in LineDown..Up) it else null }
            if (event.isCtrlPressed || event.repeatCount > 0) return null
            val letter = event.unicodeChar.takeIf { it > 0 }?.toChar()?.lowercaseChar() ?: return null
            return entries.firstOrNull { it.letter == letter }
        }
    }
}

/** Something a page can do now. The help for the keys leaves out what has no [name]. */
class Deed(val name: String?, val run: () -> Unit)

/** What the pages in front let the keys do. The page that came last counts. */
object Deeds {
    private class Given(var deeds: Map<Shortcut, Deed>)

    private val offers = mutableStateListOf<Given>()

    fun of(shortcut: Shortcut): Deed? = offers.lastOrNull { shortcut in it.deeds }?.deeds?.get(shortcut)

    val all: Map<Shortcut, Deed> get() = offers.fold(emptyMap()) { all, offer -> all + offer.deeds }

    /** Gives what a page can do to the keys, for as long as nothing covers it. */
    @Composable
    fun Offer(deeds: Map<Shortcut, Deed>) {
        if (!isInFront) return
        val offer = remember { Given(deeds) }
        SideEffect { offer.deeds = deeds }
        DisposableEffect(offer) {
            offers += offer
            onDispose { offers -= offer }
        }
    }
}

/** Goes on by what is in view, with two lines of it left to find the place again. */
suspend fun ScrollState.turnPage(way: Int) = animateScrollBy(way * viewportSize * 0.78f, Motion.standard())

/** The keys that scroll a letter: by lines, by pages and to its ends. */
fun scrollKeys(scroll: ScrollState, scope: CoroutineScope): Map<Shortcut, Deed> {
    fun key(name: String? = null, act: suspend ScrollState.() -> Unit) = Deed(name) { scope.launch { scroll.act() } }
    // Held down, the next one comes before the last has got there.
    fun line(way: Int) = key { animateScrollBy(way * viewportSize * 0.08f, tween(110, easing = LinearEasing)) }
    return mapOf(
        Shortcut.LineDown to line(1), Shortcut.LineUp to line(-1), Shortcut.Down to key { turnPage(1) }, Shortcut.Up to key { turnPage(-1) },
        Shortcut.Page to key(text(R.string.next_page)) { turnPage(1) }, Shortcut.PageBack to key(text(R.string.previous_page)) { turnPage(-1) },
        Shortcut.Top to key { animateScrollTo(0, Motion.standard()) }, Shortcut.Bottom to key { animateScrollTo(maxValue, Motion.standard()) },
    )
}
