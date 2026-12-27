package app.waftmail.features.compose.text

/** A place in the text: a line, and how many characters into it. */
data class TextPlace(val line: Int, val offset: Int) : Comparable<TextPlace> {
    override fun compareTo(other: TextPlace): Int = compareValuesBy(this, other, TextPlace::line, TextPlace::offset)
}

/** A text after a change, and where what was put into it ends. */
class Replaced(val text: RichText, val end: TextPlace)

val RichText.end: TextPlace get() = TextPlace(maxOf(0, lines.size - 1), lines.lastOrNull()?.length ?: 0)

/**
 * Replaces a part of the text, as pasting does. The first new line continues the line it is put into.
 * Into an empty line it brings its own format.
 */
fun RichText.replace(from: TextPlace, to: TextPlace, new: RichText): Replaced {
    val lines = lines.ifEmpty { listOf(RichLine()) }
    if (new.lines.isEmpty() && from >= to) return Replaced(RichText(lines), from)
    val first = lines[from.line]
    val last = lines[to.line]
    val before = if (first.style.kind.isText) first.spans(0, from.offset) else emptyList()
    val after = if (last.style.kind.isText) last.spans(to.offset, Int.MAX_VALUE) else emptyList()

    // Lines that are objects are never joined with text.
    val head = ArrayList<RichLine>()
    val tail = ArrayList<RichLine>()
    if (!first.style.kind.isText && from.offset > 0) head += first
    if (!last.style.kind.isText && to.offset == 0) tail += last
    val base = if (first.style.kind.isText) first.style else LineStyle(boxes = first.style.boxes.filter { it.kind.isAround })

    val around = base.boxes.takeWhile { it.kind.isAround }
    val middle = new.lines.ifEmpty { listOf(RichLine(base.copy(boxes = base.boxes.drop(around.size)))) }
        .mapTo(ArrayList()) { it.copy(style = it.style.copy(boxes = around + it.style.boxes)) }
    val opening = middle[0]
    if (opening.style.kind.isText && (before.isNotEmpty() || middle.size == 1 && opening.style.isUnformatted)) {
        middle[0] = RichLine(base, (before + opening.spans).joined)
    } else if (before.isNotEmpty()) {
        head += RichLine(base, before)
    }
    val closing = middle.last()
    val end: TextPlace
    if (closing.style.kind.isText) {
        end = TextPlace(middle.size - 1, closing.length)
        middle[middle.size - 1] = closing.copy(spans = (closing.spans + after).joined)
    } else {
        end = TextPlace(middle.size, 0)
        if (after.isNotEmpty() || tail.isEmpty()) tail.add(0, RichLine(LineStyle(boxes = around), after))
    }
    val all = lines.subList(0, from.line) + head + middle + tail + lines.subList(to.line + 1, lines.size)
    return Replaced(RichText(all).separated, end.copy(line = end.line + from.line + head.size))
}

/**
 * Puts whole lines in. What stands before the place ends its line there. What comes after it goes on in a
 * line of its own below, which looks as it did.
 */
fun RichText.replaceWithLines(from: TextPlace, to: TextPlace, new: RichText): Replaced {
    val first = lines.getOrElse(from.line) { RichLine() }
    val last = lines.getOrElse(to.line) { RichLine() }
    val isAfterText = first.style.kind.isText && from.offset > 0
    val isBeforeText = last.style.kind.isText && to.offset < last.length
    val open = listOf(RichLine())
    val replaced = replace(from, to, RichText((if (isAfterText) open else emptyList()) + new.lines + if (isBeforeText) open else emptyList()))
    if (!isBeforeText) return replaced
    val lines = replaced.text.lines.toMutableList()
    val below = replaced.end.line
    lines[below] = lines[below].copy(style = last.style)
    return Replaced(RichText(lines).separated, TextPlace(below - 1, lines[below - 1].length))
}

val RichText.separated: RichText
    get() {
        val styles = LineFormat.separated(lines.map { it.style })
        return RichText(lines.mapIndexed { at, line -> if (line.style == styles[at]) line else line.copy(style = styles[at]) })
    }

/** Neighbours that look the same are one. */
val List<RichSpan>.joined: List<RichSpan>
    get() {
        val out = ArrayList<RichSpan>(size)
        for (span in this) {
            val last = out.lastOrNull()
            when {
                span.text.isEmpty() -> {}
                last != null && last.html == null && span.html == null && last.marks == span.marks -> out[out.size - 1] = last.copy(text = last.text + span.text)
                else -> out += span
            }
        }
        return out
    }

/** What a pasted line also stands in: the quote or the wrapper around the place, not its list. */
private val RichBox.Kind.isAround get() = this == RichBox.Kind.Plain || this == RichBox.Kind.Quote
private val LineStyle.isUnformatted get() = kind == LineStyle.Kind.Text && boxes.all { it.kind.isAround }
