package app.waftmail.features.compose.text

import app.waftmail.features.compose.text.LineStyle.Filler
import app.waftmail.features.compose.text.LineStyle.Kind

/**
 * The text as HTML, with the tags it came with. New lines are one `<div>` each, which every mail program
 * shows without a gap.
 */
val RichText.html: String get() = RichTextWriter().run {
    lines.forEach(::write)
    finish()
}

/** The text without any markup, for the plain version of the mail. */
val RichText.plainText: String get() = buildString {
    val numbers = ListNumbers()
    var previous: LineStyle? = null
    for (line in lines) {
        val style = line.style
        previous?.let { append(if (it.isParagraph && style.isParagraph && it.boxes == style.boxes) "\n\n" else "\n") }
        previous = style
        when (style.kind) {
            Kind.Rule -> append("———")
            Kind.Island -> append(HtmlText.readable(style.tag?.open.orEmpty()))
            else -> {
                numbers.marker(style)?.let { append("  ".repeat(maxOf(0, style.boxes.count { box -> box.kind.isList } - 1))).append(it.text).append(' ') }
                for (span in line.spans) {
                    append(if (span.html == null) span.text.replace(RichSpan.BREAK, '\n').replace('\u00a0', ' ') else HtmlTree(span.html).top.firstOrNull()?.attribute("alt").orEmpty())
                }
            }
        }
    }
}

/** Counts the entries of lists from line to line. */
class ListNumbers {
    sealed interface Marker {
        val text: String

        data class Bullet(val depth: Int) : Marker {
            override val text get() = "•"
        }

        data class Number(val number: Int) : Marker {
            override val text get() = "$number."
        }
    }

    private val counts = HashMap<Int, Int>()
    private val seen = HashSet<Int>()

    /** What stands in front of a line, when it is the first one of a list entry. */
    fun marker(line: LineStyle): Marker? {
        val index = line.boxes.indexOfLast { it.kind == RichBox.Kind.Item }
        if (index <= 0 || !seen.add(line.boxes[index].id)) return null
        val list = line.boxes[index - 1]
        if (list.kind !is RichBox.Kind.Numbers) return Marker.Bullet(line.boxes.take(index).count { it.kind == RichBox.Kind.Bullets })
        return Marker.Number(counts.merge(list.id, list.kind.start) { before, _ -> before + 1 } ?: list.kind.start)
    }
}

private class RichTextWriter {
    private val out = StringBuilder()
    private var open = emptyList<RichBox>()

    /** Whether the line before was text without a tag, in the same box. */
    private var followsLooseText = false
    private var followsText = false

    fun write(line: RichLine) {
        val style = line.style
        val shared = open.zip(style.boxes).takeWhile { (old, new) -> old.id == new.id }.size
        val isSameBox = shared == open.size && shared == style.boxes.size
        if (isSameBox && style.isCode && style.kind.isText && followsText) out.append('\n')
        followsText = style.kind.isText
        if (!isSameBox) followsLooseText = false
        closeTo(shared)
        style.boxes.drop(shared).forEach { out.append(it.tag.open) }
        open = style.boxes
        if (!style.kind.isText) {
            out.append(style.tag?.open.orEmpty())
            followsLooseText = false
            return
        }
        if (style.isCode) return write(line.spans, isCode = true)
        val isLoose = style.tag == null
        val tag = style.tag ?: if (followsLooseText) RichTag.div else RichTag("", "")
        followsLooseText = isLoose && !followsLooseText
        out.append(tag.open)
        write(line.spans, isCode = false)
        // Without anything in it, a line with a tag would not be seen at all.
        val needsBreak = when (style.filler) {
            Filler.Always -> true
            Filler.WhenEmpty -> line.isEmpty
            Filler.None -> line.isEmpty && tag.open.isNotEmpty()
        }
        if (needsBreak) out.append("<br>")
        out.append(tag.close)
    }

    fun finish(): String {
        closeTo(0)
        return out.toString()
    }

    private fun closeTo(count: Int) {
        open.drop(count).asReversed().forEach { out.append(it.tag.close) }
        open = open.take(count)
    }

    private fun write(spans: List<RichSpan>, isCode: Boolean) {
        val start = out.length
        var open = emptyList<RichMark>()
        var followsSpace = true
        for (span in spans) {
            if (span.text.isEmpty()) continue
            val shared = open.zip(span.marks).takeWhile { (old, new) -> old == new }.size
            open.drop(shared).asReversed().forEach { out.append(it.tag.close) }
            span.marks.drop(shared).forEach { out.append(it.tag.open) }
            open = span.marks
            if (span.html != null) {
                out.append(span.html)
                followsSpace = false
            } else if (isCode) {
                out.append(HtmlNode.escape(span.text))
            } else {
                followsSpace = write(span.text, followsSpace, start)
            }
        }
        // A space at the end of a line would not count.
        if (!isCode) fixLastSpace(start)
        open.asReversed().forEach { out.append(it.tag.close) }
    }

    private fun fixLastSpace(start: Int) {
        if (out.length > start && out.last() == ' ') out.replace(out.length - 1, out.length, "&nbsp;")
    }

    /** Only the first of several spaces counts in HTML. The others are written as fixed spaces. */
    private fun write(text: String, after: Boolean, start: Int): Boolean {
        var followsSpace = after
        for (letter in text) {
            when (letter) {
                ' ' -> out.append(if (followsSpace) "&nbsp;" else " ")
                RichSpan.BREAK -> {
                    fixLastSpace(start)
                    out.append("<br>")
                }
                '&' -> out.append("&amp;")
                '<' -> out.append("&lt;")
                '>' -> out.append("&gt;")
                '\u00a0' -> out.append("&nbsp;")
                '\t' -> out.append("&nbsp;&nbsp; ")
                else -> out.append(letter)
            }
            followsSpace = if (letter == ' ') !followsSpace else letter == RichSpan.BREAK
        }
        return followsSpace
    }
}
