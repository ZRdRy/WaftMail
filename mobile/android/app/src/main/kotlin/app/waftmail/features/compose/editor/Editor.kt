package app.waftmail.features.compose.editor

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.features.compose.editor.EditorHistory.Change
import app.waftmail.features.compose.text.HtmlCleaner
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.features.compose.text.KeptOriginal
import app.waftmail.features.compose.text.LineFormat
import app.waftmail.features.compose.text.LineStyle
import app.waftmail.features.compose.text.Look
import app.waftmail.features.compose.text.RichBox
import app.waftmail.features.compose.text.RichLine
import app.waftmail.features.compose.text.RichMark
import app.waftmail.features.compose.text.RichSpan
import app.waftmail.features.compose.text.RichTag
import app.waftmail.features.compose.text.RichText
import app.waftmail.features.compose.text.RichTextReader
import app.waftmail.features.compose.text.TextPlace
import app.waftmail.features.compose.text.adding
import app.waftmail.features.compose.text.joined
import app.waftmail.features.compose.text.link
import app.waftmail.features.compose.text.list
import app.waftmail.features.compose.text.looks
import app.waftmail.features.compose.text.removing
import app.waftmail.features.compose.text.replace
import app.waftmail.features.compose.text.replaceWithLines
import app.waftmail.features.compose.text.separated
import app.waftmail.features.compose.text.withoutBlock
import app.waftmail.features.compose.text.withoutInnermostQuote
import app.waftmail.features.compose.text.withoutLink

/**
 * The text of a message while it is written: what it says, what is selected, and the way back. The view
 * that shows it reports what is typed, and is told what the buttons and keys have changed here.
 */
@Stable
class Editor {
    /** What is on at the caret or in the whole selection. */
    data class Formats(val looks: Set<Look> = emptySet(), val line: LineStyle = LineStyle())

    var text = RichText()
        private set

    /** The selection, or the caret where both are the same. */
    var start = 0
        private set
    var end = 0
        private set

    var formats by mutableStateOf(Formats())
        private set

    /** Nothing to see in the text. */
    var isBlank by mutableStateOf(true)
        private set

    /** Not even an empty list entry: the placeholder may stand here. */
    var isEmpty by mutableStateOf(true)
        private set

    /** While something else writes into the text. */
    var isLocked by mutableStateOf(false)

    var onChange: () -> Unit = {}
    var onFocus: (Boolean) -> Unit = {}

    /** Pictures that were pasted, by their content addresses. */
    var onPictures: (List<String>) -> Unit = {}
    var onLinkRequest: () -> Unit = {}

    /** The view the text is in, while there is one. */
    interface Host {
        /** The text or the selection have changed, and not by the keyboard. */
        fun show()

        /** Typing goes on here. It does not bring the keyboard. */
        fun focus()
    }

    var host: Host? = null

    /** The original below the text goes along with undo. */
    var readOriginal: () -> KeptOriginal? = { null }
    var restoreOriginal: (KeptOriginal?) -> Unit = {}

    val history = EditorHistory({ EditorHistory.State(text, start, end, readOriginal()) }) { state ->
        set(state.text, state.start, state.end)
        restoreOriginal(state.original)
        changed()
    }

    /** What the next letters look like. */
    private var typingMarks = emptyList<RichMark>()

    /** There is one, even when nothing was written yet. */
    private val lines: List<RichLine> get() = text.lines.ifEmpty { listOf(RichLine()) }

    // The whole text

    /** Puts a text in without a way back, as when a message is opened. */
    fun load(text: RichText) {
        put(text, 0)
        history.clear()
    }

    /** Changes the whole text in one step that can be undone. */
    fun replace(text: RichText, caret: TextPlace? = null) {
        history.willChange(Change.Command, 0)
        put(text, caret?.let(text::offset) ?: 0)
        onChange()
    }

    /** Shows another text, while something else writes into it. */
    fun put(text: RichText, caret: Int = text.length) {
        set(text, caret, caret)
        refresh()
        host?.show()
    }

    private fun set(text: RichText, start: Int, end: Int) {
        // An empty line of its own is nothing at all.
        this.text = if (text.lines.size == 1 && text.lines[0] == RichLine()) RichText() else text
        this.start = start.coerceIn(0, this.text.length)
        this.end = end.coerceIn(0, this.text.length)
    }

    /** After a change that did not come from the keyboard. */
    private fun changed(keepsMarks: Boolean = false) {
        refresh(keepsMarks)
        host?.show()
        onChange()
    }

    private fun refresh(keepsMarks: Boolean = false) {
        isBlank = text.isBlank
        isEmpty = text.length == 0 && LineFormat.Body.isOn(lines[0].style)
        updateFormats(keepsMarks)
    }

    // What the view reports

    fun select(start: Int, end: Int) {
        if (start == this.start && end == this.end) return
        this.start = start
        this.end = end
        updateFormats()
    }

    /** The caret goes to the end of the text. */
    fun moveToEnd() {
        select(text.length, text.length)
        host?.show()
    }

    /**
     * [words] have taken the place of [count] letters. [goesOn]: these were still being chosen, as in Chinese,
     * and all of that is one step. The view looks afterwards at what it says now: a return may have ended a
     * list instead.
     */
    fun typed(at: Int, count: Int, words: String, goesOn: Boolean = false) {
        if (isLocked) return
        when {
            words == "\n" -> split(at, at + count)
            words.any { it == '\n' || it == '\r' || it == '\u2029' } -> insert(RichText.plain(words.replace('\u2029', '\n')), at, at + count)
            words.isNotEmpty() && !lines[text.place(at).line].style.kind.isText -> insert(RichText.plain(words), at, at + count)
            else -> {
                if (!goesOn) history.willChange(if (words.isEmpty()) Change.Deleting else Change.Typing, at)
                // A corrected word looks as before. What replaces a selection goes on like the words in front of it.
                val marks = if (count > 0 && start == end) marks(at) else typingMarks
                val new = write(at, at + count, words, marks)
                set(new, at + words.length, at + words.length)
                history.didChange(start)
                refresh(keepsMarks = words.isNotEmpty())
                onChange()
            }
        }
    }

    private fun write(from: Int, to: Int, words: String, marks: List<RichMark>): RichText {
        val a = text.place(from)
        val b = text.place(to)
        val first = lines[a.line]
        val last = lines[b.line]
        val written = if (words.isEmpty()) emptyList() else listOf(RichSpan(words, marks))
        return when {
            a.line == b.line && first.style.kind.isText ->
                RichText(lines.with(a.line, first.copy(spans = (first.spans(0, a.offset) + written + last.spans(b.offset, Int.MAX_VALUE)).joined)))
            // Whole lines in front of another one: that stays what it is.
            words.isEmpty() && a.offset == 0 && (last.style.kind.isText || b.offset == 0) -> {
                val rest = if (last.style.kind.isText) last.copy(spans = last.spans(b.offset, Int.MAX_VALUE)) else last
                RichText(lines.take(a.line) + rest + lines.drop(b.line + 1)).separated
            }
            else -> text.replace(a, b, if (written.isEmpty()) RichText() else RichText(listOf(RichLine(spans = written)))).text
        }
    }

    private fun List<RichLine>.with(index: Int, line: RichLine): List<RichLine> = toMutableList().also { it[index] = line }

    // Formats at the caret

    private fun updateFormats(keepsMarks: Boolean = false) {
        if (!keepsMarks) typingMarks = marksAtCaret()
        val selected = part(start, end).lines.flatMap { it.spans }
        val looks = if (selected.isEmpty()) typingMarks.looks else selected.map { it.marks.looks }.reduce { all, looks -> all intersect looks }
        formats = Formats(looks, lines[text.place(start).line].style)
    }

    /** The marks typing goes on with: those of the letter before, but a link ends where it ends. */
    private fun marksAtCaret(): List<RichMark> {
        val place = text.place(start)
        val line = lines[place.line]
        if (line.spans.isEmpty()) return typingMarks.withoutLink()
        if (place.offset == 0) return line.marks(0).withoutLink()
        val before = line.marks(place.offset - 1)
        return if (place.offset < line.length && line.marks(place.offset).link == before.link) before else before.withoutLink()
    }

    private fun RichLine.marks(offset: Int): List<RichMark> = spans(offset, offset + 1).firstOrNull()?.marks.orEmpty()
    private fun marks(offset: Int): List<RichMark> = text.place(offset).let { lines[it.line].marks(it.offset) }

    // Words

    fun toggle(look: Look) {
        if (isLocked || formats.line.isCode) return
        val isOn = look in formats.looks
        fun change(marks: List<RichMark>) = if (isOn) marks.removing(look) else marks.adding(RichMark.of(look))
        if (start == end) {
            typingMarks = change(typingMarks)
            updateFormats(keepsMarks = true)
        } else {
            changeMarks(start, end, ::change)
        }
    }

    /** Makes the selected words a link, or an ordinary text again. */
    fun setLink(address: String?) {
        val (from, to) = linkRange()
        changeMarks(from, to) { marks -> marks.withoutLink().let { if (address == null) it else it.adding(RichMark.link(address)) } }
    }

    val selectedLink: String? get() = typingMarks.link ?: part(start, end).lines.firstNotNullOfOrNull { line -> line.spans.firstNotNullOfOrNull { it.marks.link } }

    /** The selection, or the whole link the caret stands in. */
    private fun linkRange(): Pair<Int, Int> {
        val link = typingMarks.link
        if (start != end || link == null) return start to end
        val place = text.place(start)
        val line = lines[place.line]
        fun isLink(offset: Int) = offset in 0..<line.length && line.marks(offset).link == link
        var from = place.offset
        var to = place.offset
        while (isLink(from - 1)) from--
        while (isLink(to)) to++
        val begin = text.start(place.line)
        return begin + from to begin + to
    }

    private fun changeMarks(from: Int, to: Int, change: (List<RichMark>) -> List<RichMark>) {
        if (from >= to || isLocked) return
        history.willChange(Change.Command, from)
        val a = text.place(from)
        val b = text.place(to)
        val new = lines.mapIndexed { at, line ->
            if (at !in a.line..b.line || !line.style.kind.isText) return@mapIndexed line
            val first = if (at == a.line) a.offset else 0
            val last = if (at == b.line) b.offset else line.length
            val changed = line.spans(first, last).map { it.copy(marks = change(it.marks)) }
            line.copy(spans = (line.spans(0, first) + changed + line.spans(last, Int.MAX_VALUE)).joined)
        }
        set(RichText(new), from, to)
        changed()
    }

    // Lines

    private fun setStyles(styles: List<LineStyle>) =
        set(RichText(lines.mapIndexed { at, line -> if (line.style == styles[at]) line else line.copy(style = styles[at]) }), start, end)

    fun toggle(format: LineFormat) {
        if (isLocked) return
        history.willChange(Change.Command, start)
        val first = text.place(start)
        val last = text.place(end)
        // A selection that ends in front of a line does not touch it.
        val selected = first.line..if (last.offset == 0 && last.line > first.line) last.line - 1 else last.line
        if (format == LineFormat.Code && !selected.all { lines[it].style.isCode }) {
            // Code has no bold words or links.
            val bare = lines.mapIndexed { at, line -> if (at in selected) line.copy(spans = line.spans.map { it.copy(marks = emptyList()) }.joined) else line }
            set(RichText(bare), start, end)
            typingMarks = emptyList()
        }
        setStyles(format.toggled(lines.map { it.style }, selected))
        changed()
    }

    /** A line across the page at the caret, with an empty line under it to go on. */
    fun insertRule() {
        val rule = RichLine(LineStyle(LineStyle.Kind.Rule, tag = RichTag("<hr>", ""), filler = LineStyle.Filler.None))
        insert(RichText(listOf(rule, RichLine())))
    }

    /**
     * Puts text at the caret or over the selection, as one step. [asLines]: it does not go on in the line it
     * is put into, and nothing goes on in its last one.
     */
    fun insert(new: RichText, from: Int = start, to: Int = end, asLines: Boolean = false) {
        if (isLocked) return
        history.willChange(Change.Command, from)
        val a = text.place(from)
        val b = text.place(to)
        val replaced = if (asLines) text.replaceWithLines(a, b, new) else text.replace(a, b, new)
        val caret = replaced.text.offset(replaced.end)
        set(replaced.text, caret, caret)
        changed()
    }

    /** Return: a line becomes two, or the empty last one of a list leaves it. */
    fun split(from: Int = start, to: Int = end) {
        if (isLocked) return
        val a = text.place(from)
        val b = text.place(to)
        val first = lines[a.line]
        val last = lines[b.line]
        if (!first.style.kind.isText || !last.style.kind.isText) return insert(RichText(listOf(RichLine(), RichLine())), from, to)
        history.willChange(Change.Command, from)
        val marks = typingMarks.withoutLink()
        if (from == to && first.length == 0 && LineFormat.leavesOnReturn(first.style, lines.getOrNull(a.line + 1)?.style)) {
            val style = if (first.style.isCode || first.style.list != null) first.style.withoutBlock else first.style.withoutInnermostQuote
            setStyles(LineFormat.separated(lines.mapIndexed { at, line -> if (at == a.line) style else line.style }))
        } else {
            val (upper, lower) = LineFormat.split(first.style, isUpperEmpty = a.offset == 0, isLowerEmpty = b.offset == last.length)
            val parts = listOf(RichLine(upper, first.spans(0, a.offset)), RichLine(lower, last.spans(b.offset, Int.MAX_VALUE)))
            set(RichText(lines.take(a.line) + parts + lines.drop(b.line + 1)).separated, from + 1, from + 1)
        }
        typingMarks = if (lines[text.place(start).line].style.isCode) emptyList() else marks
        changed(keepsMarks = true)
    }

    /**
     * Backspace at the beginning of a list entry, a quote or a heading makes it ordinary text first, and only
     * then joins it with the line above. `false`: there was nothing of the kind to do.
     */
    fun leaveFormat(): Boolean {
        val place = text.place(start)
        if (isLocked || start != end || place.offset != 0) return false
        val line = lines[place.line].style
        val previous = lines.getOrNull(place.line - 1)?.style
        if (previous != null && !previous.kind.isText && line.kind.isText) {
            // The line or picture above goes as a whole.
            delete(text.start(place.line - 1), start)
            return true
        }
        val item = line.boxes.lastOrNull { it.kind == RichBox.Kind.Item }
        val isFirstOfItem = item != null && previous?.boxes.orEmpty().none { it.id == item.id }
        val outdented = LineFormat.outdented(line, isFirstOfItem) ?: return false
        history.willChange(Change.Command, start)
        setStyles(LineFormat.separated(lines.mapIndexed { at, other -> if (at == place.line) outdented else other.style }))
        changed()
        return true
    }

    fun delete(from: Int = start, to: Int = end) {
        if (isLocked || from >= to) return
        history.willChange(Change.Command, from)
        set(write(from, to, "", emptyList()), from, from)
        changed()
    }

    /** Takes words to another place in the text, as one step. */
    fun move(from: Int, to: Int, place: Int) {
        if (isLocked || from >= to || place in from..to) return
        history.willChange(Change.Command, from)
        val words = part(from, to)
        val (a, b, target) = listOf(from, to, place).map(text::place)
        // First what comes later in the text: the other place stays where it is.
        if (place < from) {
            val replaced = text.replace(a, b, RichText()).text.replace(target, target, words)
            val caret = replaced.text.offset(replaced.end)
            set(replaced.text, caret, caret)
        } else {
            val new = text.replace(target, target, words).text.replace(a, b, RichText()).text
            set(new, place, place)
        }
        changed()
    }

    // Copying and pasting

    /** These words, as they are copied. */
    fun part(from: Int, to: Int): RichText {
        if (from >= to) return RichText()
        val a = text.place(from)
        val b = text.place(to)
        return RichText((a.line..b.line).map { at ->
            val line = lines[at]
            if (line.style.kind.isText) line.copy(spans = line.spans(if (at == a.line) a.offset else 0, if (at == b.line) b.offset else Int.MAX_VALUE)) else line
        })
    }

    /** Puts in words from elsewhere, looking as they do there if there is HTML of them. */
    fun paste(plain: String, html: String? = null, isPlain: Boolean = false) {
        if (isLocked) return
        val address = HtmlText.trimmed(plain)
        val keepsLooks = !isPlain && !formats.line.isCode
        if (start != end && keepsLooks && web.matches(address)) return setLink(address)
        val rich = if (html != null && keepsLooks) RichTextReader.read(HtmlCleaner.editor.clean(html)).takeUnless { it.isBlank } else null
        val new = rich ?: RichText.plain(plain)
        if (new.lines.isNotEmpty()) insert(new)
    }

    private companion object {
        val web = Regex("https?://\\S+")
    }
}
