package app.waftmail.features.compose.editor

import android.content.Context
import android.text.Spannable
import android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
import android.text.Spanned.SPAN_INCLUSIVE_EXCLUSIVE
import android.text.Spanned.SPAN_PRIORITY_SHIFT
import app.waftmail.features.compose.text.LineStyle
import app.waftmail.features.compose.text.RichLine
import app.waftmail.features.compose.text.RichMark
import app.waftmail.features.compose.text.RichSpan
import app.waftmail.features.compose.text.RichText

/**
 * The text as a view holds it. An object is one character, and a line break inside a line is one more line
 * end. At the end stands a character without any width: a view knows nothing of a last line that is empty.
 */
val RichText.letters: String
    get() = buildString(length + 1) {
        lines.forEachIndexed { at, line ->
            if (at > 0) append('\n')
            if (line.style.kind.isText) line.spans.forEach { append(it.text.replace(RichSpan.BREAK, '\n')) } else append(RichSpan.OBJECT)
        }
        append(END)
    }

const val END = '\u200b'

/** Gives the letters in a view their looks. Only what differs is touched, so typing stays undisturbed. */
class EditorDress(private val context: Context) {
    private var style: EditorStyle? = null
    private var width = 0
    private var lines = emptyList<RichLine>()
    private var looks = emptyList<LineLook>()
    private var spans = emptyList<LineSpan>()

    /** Of the last one known here, if the text goes on in another view: this one is still drawn while its window closes. */
    fun look(line: Int): LineLook = looks[minOf(line, looks.lastIndex)]

    /** [letters] say what [text] says. */
    fun dress(letters: Spannable, text: RichText, style: EditorStyle, width: Int) {
        val isNew = style != this.style
        if (isNew || width != this.width) {
            // Objects are drawn for a width, the rest is not.
            letters.getSpans(0, letters.length, ObjectSpan::class.java).forEach(letters::removeSpan)
            if (isNew) {
                spans.forEach(letters::removeSpan)
                spans = emptyList()
                letters.getSpans(0, letters.length, MarksSpan::class.java).forEach(letters::removeSpan)
            }
            this.style = style
            this.width = width
            lines = emptyList()
        }
        val old = lines
        lines = text.lines.ifEmpty { EMPTY }
        if (isNew || lines.size != old.size || lines.indices.any { lines[it].style !== old[it].style }) looks = style.looks(lines.map { it.style })
        setLines(letters, text, style)

        val same = lines.zip(old).takeWhile { (new, old) -> new === old }.size
        val sameBelow = lines.drop(same).asReversed().zip(old.drop(same).asReversed()).takeWhile { (new, old) -> new === old }.size
        if (same + sameBelow < lines.size) setWords(letters, text, same..<lines.size - sameBelow, style)
    }

    private fun setLines(letters: Spannable, text: RichText, style: EditorStyle) {
        val ends = lines.indices.map { if (it + 1 < lines.size) text.start(it + 1) else letters.length }
        fun fits(span: LineSpan, line: Int) = span.look == looks[line] && letters.getSpanStart(span) == text.start(line) && letters.getSpanEnd(span) == ends[line]
        val most = minOf(spans.size, lines.size)
        var first = 0
        while (first < most && fits(spans[first], first)) first++
        var last = 0
        while (last < most - first && fits(spans[spans.size - 1 - last], lines.size - 1 - last)) last++
        if (first == spans.size && first == lines.size) return
        for (at in first..<spans.size - last) letters.removeSpan(spans[at])
        val new = (first..<lines.size - last).map { at ->
            // They come before the marks of words, which change what the line makes of the letters.
            LineSpan.of(looks[at], style).also { letters.setSpan(it, text.start(at), ends[at], SPAN_INCLUSIVE_EXCLUSIVE or (1 shl SPAN_PRIORITY_SHIFT)) }
        }
        spans = spans.take(first) + new + spans.takeLast(last)
    }

    private class Run(val start: Int, val end: Int, val marks: List<RichMark>, val html: String?, val kind: LineStyle.Kind, val room: Int)

    private fun setWords(letters: Spannable, text: RichText, range: IntRange, style: EditorStyle) {
        val from = text.start(range.first)
        val to = if (range.last + 1 < lines.size) text.start(range.last + 1) else letters.length
        val marks = letters.getSpans(from, to, MarksSpan::class.java).toMutableList()
        val objects = letters.getSpans(from, to, ObjectSpan::class.java).toMutableList()
        for (run in range.flatMap { runs(it, text.start(it)) }) {
            if (run.html != null) {
                val old = objects.find { it.html == run.html && it.room == run.room && letters.getSpanStart(it) == run.start }
                if (old != null) objects -= old else letters.setSpan(ObjectSpan(context, run.html, run.kind, run.room, style), run.start, run.end, SPAN_EXCLUSIVE_EXCLUSIVE)
            }
            if (run.marks.isNotEmpty()) {
                val old = marks.find { it.marks == run.marks && letters.getSpanStart(it) == run.start }
                if (old != null) marks -= old
                if (old == null || letters.getSpanEnd(old) != run.end) letters.setSpan(old ?: MarksSpan(run.marks, style), run.start, run.end, SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        }
        marks.forEach(letters::removeSpan)
        objects.forEach(letters::removeSpan)
    }

    private fun runs(at: Int, start: Int): List<Run> {
        val line = lines[at]
        val kind = line.style.kind
        // One less: what is exactly as wide as a row does not stay on it.
        val room = maxOf(1, width - looks[at].indent - 1)
        if (!kind.isText) return listOf(Run(start, start + 1, emptyList(), line.style.tag?.open.orEmpty(), kind, room))
        var next = start
        return line.spans.map { span -> Run(next, next + span.text.length, span.marks, span.html, kind, room).also { next = it.end } }
    }

    private companion object {
        val EMPTY = listOf(RichLine())
    }
}
