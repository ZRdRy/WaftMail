package app.waftmail.features.compose.text

import app.waftmail.features.compose.text.LineStyle.Filler
import app.waftmail.features.compose.text.LineStyle.Kind

/** The formats that apply to whole lines. */
sealed interface LineFormat {
    data class Heading(val level: Int) : LineFormat
    data object Body : LineFormat
    data object Quote : LineFormat
    data object Bullets : LineFormat
    data object Numbers : LineFormat
    data object Code : LineFormat

    fun isOn(style: LineStyle): Boolean = when (this) {
        is Heading -> style.kind == Kind.Heading(level)
        Body -> style.kind == Kind.Text && style.boxes.all { it.kind == RichBox.Kind.Plain }
        Quote -> style.isQuote
        Bullets -> style.list?.kind == RichBox.Kind.Bullets
        Numbers -> style.list?.kind is RichBox.Kind.Numbers
        Code -> style.isCode
    }

    /** Turns the format on for the lines in [range], or off when all of them have it. */
    fun toggled(lines: List<LineStyle>, range: IntRange): List<LineStyle> {
        val targets = range.filter { lines[it].kind.isText }
        if (targets.isEmpty()) return lines
        val new = lines.toMutableList()
        if (this == Body || targets.all { isOn(lines[it]) }) {
            for (index in targets) new[index] = turnedOff(lines[index])
        } else {
            turnOn(targets, new)
        }
        return separated(new)
    }

    private fun turnedOff(line: LineStyle): LineStyle = when (this) {
        Body -> line.plain
        Quote -> line.withoutInnermostQuote
        else -> line.withoutBlock
    }

    private fun turnOn(targets: List<Int>, lines: MutableList<LineStyle>) {
        when (this) {
            Body -> {}
            is Heading -> for (index in targets) {
                val line = lines[index].withoutBlock
                lines[index] = line.copy(kind = Kind.Heading(level), tag = (line.tag ?: RichTag.div).renamed("h$level"))
            }
            Quote -> {
                val quote = RichBox.quote()
                val depth = targets.minOf { index -> lines[index].boxes.takeWhile { it.kind == RichBox.Kind.Plain }.size }
                for (index in targets) {
                    val line = lines[index]
                    if (!line.isQuote) lines[index] = line.copy(boxes = line.boxes.take(depth) + quote + line.boxes.drop(depth))
                }
            }
            Code -> {
                val code = RichBox.code()
                for (index in targets) {
                    val line = lines[index].withoutBlock
                    lines[index] = line.copy(boxes = line.boxes + code, tag = null, filler = Filler.None)
                }
            }
            Bullets, Numbers -> turnOnList(targets, lines)
        }
    }

    private fun turnOnList(targets: List<Int>, lines: MutableList<LineStyle>) {
        val new = if (this == Bullets) RichBox.bullets() else RichBox.numbers()
        // The lines join a list of the same kind right above or below them.
        fun neighbour(index: Int, line: LineStyle): RichBox? {
            val other = lines.getOrNull(index)?.takeIf(::isOn) ?: return null
            val position = other.boxes.indexOfLast { it.kind.isList }
            return other.boxes[position].takeIf { other.boxes.take(position).map { it.id } == line.boxes.map { it.id } }
        }
        for (index in targets) {
            val old = lines[index].list
            if (old != null) {
                // Another kind of list: its entries stay entries.
                for (other in targets) lines[other] = lines[other].let { line -> line.copy(boxes = line.boxes.map { if (it.id == old.id) new else it }) }
                continue
            }
            val line = lines[index].withoutBlock
            val list = neighbour(index - 1, line) ?: neighbour(index + 1, line) ?: new
            lines[index] = line.copy(boxes = line.boxes + list + RichBox.item(), tag = line.tag.takeIf { it?.open != "<div>" })
        }
    }

    companion object {
        /** The two lines a line becomes when it is split. */
        fun split(line: LineStyle, isUpperEmpty: Boolean, isLowerEmpty: Boolean): Pair<LineStyle, LineStyle> {
            var upper = line
            var lower = line.copy(filler = if (line.isCode) Filler.None else Filler.WhenEmpty)
            if (upper.filler == Filler.Always || isUpperEmpty && !line.isCode) upper = upper.copy(filler = Filler.WhenEmpty)
            val item = lower.boxes.indexOfLast { it.kind == RichBox.Kind.Item }
            if (item >= 0 && !line.isCode) lower = lower.copy(boxes = lower.boxes.take(item) + RichBox.item() + lower.boxes.drop(item + 1))
            // The line after a heading is text again.
            if (line.kind is Kind.Heading) {
                if (isLowerEmpty) lower = lower.copy(kind = Kind.Text, tag = RichTag.div) else if (isUpperEmpty) upper = upper.copy(kind = Kind.Text, tag = RichTag.div)
            }
            return upper to lower
        }

        /** Whether return in this empty line ends its list, quote or code instead of adding a line. */
        fun leavesOnReturn(line: LineStyle, next: LineStyle?): Boolean =
            if (line.isCode) next?.boxes?.lastOrNull()?.id != line.boxes.last().id else line.list != null || line.isQuote

        /**
         * The line without the innermost thing that sets it apart: what backspace at its beginning takes
         * away. `null` when there is nothing left to take.
         */
        fun outdented(line: LineStyle, isFirstOfItem: Boolean): LineStyle? {
            if (line.kind is Kind.Heading || line.isCode) return line.withoutBlock
            val last = line.boxes.lastOrNull { it.kind != RichBox.Kind.Plain } ?: return null
            if (last.kind == RichBox.Kind.Quote) return line.withoutInnermostQuote
            return if (isFirstOfItem) line.withoutBlock else null
        }

        /**
         * Gives lists and quotes that another line now interrupts an identity of their own, so that each
         * counts and is written by itself.
         */
        fun separated(lines: List<LineStyle>): List<LineStyle> {
            val seen = HashSet<Int>()
            val renamed = HashMap<Int, Int>()
            var open = emptyList<Int>()
            return lines.map { line ->
                if (line.boxes.isEmpty()) return@map line.also { open = emptyList() }
                val path = ArrayList<Int>()
                val boxes = line.boxes.map { box ->
                    var id = renamed[box.id] ?: box.id
                    val continues = open.getOrNull(path.size) == id && path == open.take(path.size)
                    if (!continues && id in seen) {
                        id = RichBox.newId()
                        renamed[box.id] = id
                    }
                    seen += id
                    path += id
                    if (id == box.id) box else box.copy(id = id)
                }
                open = path
                if (boxes == line.boxes) line else line.copy(boxes = boxes)
            }
        }
    }
}

/** The list the line is an entry of. */
val LineStyle.list: RichBox? get() = if (isCode) null else boxes.lastOrNull { it.kind.isList }

/** Text without any format. */
val LineStyle.plain: LineStyle get() = withoutBlock.let { line -> line.copy(boxes = line.boxes.filter { it.kind == RichBox.Kind.Plain }) }

/** Without heading, list or code. A list inside another list steps out by one. */
val LineStyle.withoutBlock: LineStyle
    get() {
        if (kind is Kind.Heading) return copy(kind = Kind.Text, tag = tag?.renamed("div"))
        if (isCode) return copy(boxes = boxes.dropLast(1), tag = RichTag.div, filler = Filler.WhenEmpty)
        val position = boxes.indexOfLast { it.kind.isList }
        if (position < 0) return this
        val rest = boxes.take(position)
        // Inside an outer entry, the line becomes one of its neighbours.
        return if (rest.lastOrNull()?.kind == RichBox.Kind.Item) copy(boxes = rest.dropLast(1) + RichBox.item()) else copy(boxes = rest, tag = tag ?: RichTag.div)
    }

val LineStyle.withoutInnermostQuote: LineStyle
    get() {
        val position = boxes.indexOfLast { it.kind == RichBox.Kind.Quote }
        if (position < 0) return this
        val line = copy(boxes = boxes.take(position) + boxes.drop(position + 1))
        return if (tag == null && line.boxes.lastOrNull()?.kind != RichBox.Kind.Item && !line.isCode) line.copy(tag = RichTag.div) else line
    }

/** The same tag with another name. It keeps its style, like the alignment. */
private fun RichTag.renamed(name: String): RichTag {
    val node = HtmlTree(open).top.firstOrNull() ?: return RichTag(name)
    return RichTag(HtmlNode.tag(name, node.attributes.filter { it.name == "style" || it.name == "align" || it.name == "dir" }), "</$name>")
}
