package app.waftmail.stores

import androidx.annotation.DrawableRes
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Rect
import app.waftmail.R
import app.waftmail.ui.Haptic
import app.waftmail.ui.text
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** A question that must be answered before something happens. For what cannot be undone. */
class Question(
    val title: String, val text: String? = null, val confirm: String, val isDestructive: Boolean = false,
    /** A second way to say yes. */
    val other: Pair<String, () -> Unit>? = null,
    val run: () -> Unit,
)

/** The short notes at the bottom of the screen, most with a way back, and the questions. Both show above any sheet. */
class Toasts {
    class Toast(
        val text: String, @param:DrawableRes val icon: Int, val undoTitle: String, val undo: (() -> Unit)?,
        /** Counts down in the note, for something that happens when time is up. */
        val isCountdown: Boolean, val seconds: Double,
        /** Runs when the note goes away without being undone. */
        val onEnd: (() -> Unit)?,
    ) {
        val ends = System.currentTimeMillis() + (seconds * 1000).toLong()
    }

    var current by mutableStateOf<Toast?>(null)
        private set
    var question by mutableStateOf<Question?>(null)

    /** Where a page has room for the notes, in the window; see `holdsNotes`. */
    val rooms = mutableStateMapOf<Any, Rect>()
    private var timer: Job? = null

    /**
     * [undo] puts a button on the note that takes back what it says. With [onEnd] that button is the last
     * chance: it runs when the note goes away without it.
     */
    fun show(
        text: String, @DrawableRes icon: Int = R.drawable.ic_check, seconds: Double = 4.2, undoTitle: String = text(R.string.undo),
        onEnd: (() -> Unit)? = null, undo: (() -> Unit)? = null,
    ) = present(Toast(text, icon, undoTitle, undo, false, seconds, onEnd))

    /** Counts down to something that [undo] can still stop. */
    fun countDown(text: String, seconds: Double, undo: () -> Unit) = present(Toast(text, 0, text(R.string.undo), undo, true, seconds, null))

    /** [undo] takes back what was done before it went wrong. */
    fun show(error: Throwable, undo: (() -> Unit)? = null) {
        Haptic.warning()
        show(error.message ?: error.toString(), R.drawable.ic_error, 6.0, undo = undo)
    }

    fun ask(question: Question) {
        this.question = question
    }

    private fun present(toast: Toast) {
        finish()
        current = toast
        timer = app.scope.launch {
            delay((toast.seconds * 1000).toLong())
            if (current === toast) finish()
        }
    }

    fun undoCurrent() {
        val toast = current ?: return
        timer?.cancel()
        current = null
        Haptic.tap()
        toast.undo?.invoke()
    }

    /** Takes the note away; what was waiting for its end happens now. */
    fun finish() {
        val toast = current ?: return
        timer?.cancel()
        current = null
        toast.onEnd?.invoke()
    }
}
