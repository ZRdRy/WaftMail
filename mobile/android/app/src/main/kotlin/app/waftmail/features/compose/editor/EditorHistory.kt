package app.waftmail.features.compose.editor

import app.waftmail.features.compose.text.KeptOriginal
import app.waftmail.features.compose.text.RichText

/** Undo for the editor. It keeps whole states of the text, one for each run of typing and one for each command. */
class EditorHistory(private val read: () -> State, private val restore: (State) -> Unit) {
    class State(
        val text: RichText, val start: Int, val end: Int,
        /** The original below the text, which can be moved into it. */
        val original: KeptOriginal?,
    ) {
        fun saysTheSame(other: State) = text == other.text && original == other.original
    }

    enum class Change { Typing, Deleting, Command }

    private class Last(val change: Change, var time: Long, var position: Int)

    private val before = ArrayDeque<State>()
    private val after = ArrayDeque<State>()
    private var last: Last? = null

    val canUndo: Boolean get() = before.isNotEmpty()
    val canRedo: Boolean get() = after.isNotEmpty()

    /** Call before the text changes. Typing without a break is one step. */
    fun willChange(change: Change, position: Int) {
        val now = System.nanoTime()
        val last = last
        this.last = Last(change, now, position)
        if (change != Change.Command && last?.change == change && now - last.time < PAUSE && last.position - position in -1..1) return
        after.clear()
        val state = read()
        // Announced twice, or announced and then nothing came of it.
        if (before.lastOrNull()?.saysTheSame(state) == true) return
        before += state
        if (before.size > LIMIT) before.removeFirst()
    }

    /** Where typing goes on from here, so that the next letter belongs to the same step. */
    fun didChange(position: Int) {
        last?.position = position
        last?.time = System.nanoTime()
    }

    /** The next change starts a step of its own. */
    fun pause() {
        last = null
    }

    fun clear() {
        before.clear()
        after.clear()
        last = null
    }

    fun undo() = go(before, after)
    fun redo() = go(after, before)

    private fun go(from: ArrayDeque<State>, to: ArrayDeque<State>) {
        val state = from.removeLastOrNull() ?: return
        to += read()
        last = null
        restore(state)
    }

    private companion object {
        const val PAUSE = 1_500_000_000L
        const val LIMIT = 60
    }
}
