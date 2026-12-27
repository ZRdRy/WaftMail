package app.waftmail.features.compose.text

import java.util.concurrent.atomic.AtomicInteger

/**
 * The text of a message as lines. Lines and marks remember the tags they came from, so a draft written on
 * another device goes back the way it came.
 */
data class RichText(val lines: List<RichLine> = emptyList()) {
    /** Where each line begins, as the page counts: with one character between two of them. */
    private val starts: IntArray by lazy(LazyThreadSafetyMode.NONE) {
        var next = 0
        IntArray(lines.size) { at -> next.also { next += lines[at].length + 1 } }
    }
    val length: Int get() = if (lines.isEmpty()) 0 else starts.last() + lines.last().length

    fun start(line: Int): Int = if (lines.isEmpty()) 0 else starts[line]
    fun offset(place: TextPlace): Int = start(place.line) + minOf(place.offset, lines.getOrNull(place.line)?.length ?: 0)

    fun place(offset: Int): TextPlace {
        val found = starts.binarySearch(offset)
        val line = maxOf(0, if (found >= 0) found else -found - 2)
        return TextPlace(line, offset - start(line))
    }

    /** Nothing to see in it. */
    val isBlank: Boolean
        get() = lines.all { line -> line.style.kind.isText && line.spans.all { it.html == null && HtmlText.trimmed(it.text).isEmpty() } }

    /** Without the empty lines at its end. */
    val trimmedEnd: RichText get() = RichText(lines.dropLastWhile { it.style.kind.isText && HtmlText.trimmed(it.text).isEmpty() })

    companion object {
        /** Plain text, a line for each of its lines. */
        fun plain(text: String): RichText = if (text.isEmpty()) RichText() else RichText(
            HtmlText.withPlainLineEnds(text).split('\n').map { line -> RichLine(spans = if (line.isEmpty()) emptyList() else listOf(RichSpan(line))) },
        )
    }
}

data class RichLine(val style: LineStyle = LineStyle(), val spans: List<RichSpan> = emptyList()) {
    val text: String get() = spans.joinToString("") { it.text }
    val isEmpty: Boolean get() = spans.all { it.text.isEmpty() }

    /** As the page counts: an object is one character. */
    val length: Int get() = if (style.kind.isText) spans.sumOf { it.text.length } else 1

    fun spans(from: Int, to: Int): List<RichSpan> {
        var position = 0
        return spans.mapNotNull { span ->
            val start = maxOf(from - position, 0)
            val end = minOf(to - position, span.text.length)
            position += span.text.length
            if (start < end) span.copy(text = span.text.substring(start, end)) else null
        }
    }
}

/** What a line is and what it stands in. */
data class LineStyle(
    val kind: Kind = Kind.Text,
    /** Outermost first. */
    val boxes: List<RichBox> = emptyList(),
    /** `null` for text without a tag of its own. */
    val tag: RichTag? = RichTag.div, val filler: Filler = Filler.WhenEmpty,
) {
    sealed interface Kind {
        data object Text : Kind
        data class Heading(val level: Int) : Kind

        /** A horizontal line. */
        data object Rule : Kind

        /** HTML that cannot be edited here. It is kept as it is, in the tag. */
        data object Island : Kind

        val isText: Boolean get() = this != Rule && this != Island
    }

    /** The `<br>` at the end of a line, which shows nothing. */
    enum class Filler {
        None,

        /** Keeps an empty line open. */
        WhenEmpty,
        Always,
    }

    val isCode: Boolean get() = boxes.lastOrNull()?.kind == RichBox.Kind.Code
    val isQuote: Boolean get() = boxes.any { it.kind == RichBox.Kind.Quote }
    val isParagraph: Boolean get() = kind == Kind.Text && tag != null && tag.open.startsWith("<p") && tag.close == "</p>"
}

/** Something lines stand in: a list, one entry of it, a quote. Lines with the same [id] stand in the same one. */
data class RichBox(val kind: Kind, val tag: RichTag, val id: Int = newId()) {
    sealed interface Kind {
        data object Quote : Kind
        data object Bullets : Kind
        data class Numbers(val start: Int = 1) : Kind
        data object Item : Kind
        data object Code : Kind

        /** It only groups lines. */
        data object Plain : Kind

        val isList: Boolean get() = this == Bullets || this is Numbers
    }

    companion object {
        private val ids = AtomicInteger()

        fun newId(): Int = ids.incrementAndGet()

        fun quote() = RichBox(Kind.Quote, RichTag("blockquote"))
        fun bullets() = RichBox(Kind.Bullets, RichTag("ul"))
        fun numbers() = RichBox(Kind.Numbers(), RichTag("ol"))
        fun item() = RichBox(Kind.Item, RichTag("li"))
        fun code() = RichBox(Kind.Code, RichTag("<pre><code>", "</code></pre>"))
    }
}

/** A start tag as it was written, and what ends it. */
data class RichTag(val open: String, val close: String) {
    constructor(name: String) : this("<$name>", "</$name>")

    companion object {
        val div = RichTag("div")
    }
}

/** Text that looks the same throughout. */
data class RichSpan(
    /** Line breaks inside a line are [BREAK]. An object is one character, [OBJECT]. */
    val text: String,
    /** Outermost first. */
    val marks: List<RichMark> = emptyList(),
    /** Of something that is not text, like a picture. */
    val html: String? = null,
) {
    companion object {
        const val BREAK = '\u2028'
        const val OBJECT = '\ufffc'
    }
}

/** What a mark makes of the text. */
enum class Look { Bold, Italic, Underline, Strike, Code }

/** A tag around a few words: bold, a link, a colour, or one from another mail program. */
data class RichMark(val tag: RichTag, val looks: Set<Look> = emptySet(), val link: String? = null, val color: String? = null) {
    /** How far out a mark stands: a link holds a colour, a colour holds bold text, and so on. */
    val rank: Int
        get() = when {
            link != null -> 0
            color != null -> 1
            else -> when (looks.singleOrNull()) {
                Look.Bold -> 2
                Look.Code -> 3
                Look.Italic -> 4
                Look.Strike -> 5
                Look.Underline -> 6
                null -> 1
            }
        }

    /** The mark without these looks. A tag that does more keeps the rest of its style. */
    fun without(gone: Set<Look>): RichMark? {
        if (looks.none { it in gone }) return this
        val rest = copy(looks = looks - gone)
        val otherwise = if (link == null && color == null) null else rest
        val node = HtmlTree(tag.open).top.firstOrNull()
        val style = node?.attribute("style") ?: return otherwise
        if (node.name != "span" && node.name != "font" && node.name != "a") return otherwise
        val dropped = gone.mapNotNull(properties::get)
        val kept = style.split(';').filter { declaration ->
            val property = HtmlText.trimmed(declaration.substringBefore(':')).lowercase()
            property.isNotEmpty() && dropped.none(property::startsWith)
        }
        val attributes = node.attributes.mapNotNull { if (it.name != "style") it else if (kept.isEmpty()) null else it.copy(value = kept.joinToString(";")) }
        return if (attributes.isEmpty()) null else rest.copy(tag = tag.copy(open = HtmlNode.tag(node.name.orEmpty(), attributes)))
    }

    companion object {
        val bold = RichMark(RichTag("strong"), setOf(Look.Bold))
        val italic = RichMark(RichTag("em"), setOf(Look.Italic))
        val underline = RichMark(RichTag("u"), setOf(Look.Underline))
        val strike = RichMark(RichTag("s"), setOf(Look.Strike))

        fun of(look: Look): RichMark = when (look) {
            Look.Bold -> bold
            Look.Italic -> italic
            Look.Underline -> underline
            Look.Strike -> strike
            Look.Code -> RichMark(RichTag("code"), setOf(Look.Code))
        }

        fun link(address: String): RichMark {
            val attributes = listOf("target" to "_blank", "rel" to "noopener noreferrer nofollow", "href" to address)
            return RichMark(RichTag(HtmlNode.tag("a", attributes.map { HtmlNode.Attribute(it.first, it.second) }), "</a>"), link = address)
        }

        private val properties =
            mapOf(Look.Bold to "font-weight", Look.Italic to "font-style", Look.Underline to "text-decoration", Look.Strike to "text-decoration")
    }
}

val List<RichMark>.looks: Set<Look> get() = flatMapTo(mutableSetOf()) { it.looks }
val List<RichMark>.link: String? get() = lastOrNull { it.link != null }?.link
val List<RichMark>.color: String? get() = lastOrNull { it.color != null }?.color

/** With [mark] in its place among the others. */
fun List<RichMark>.adding(mark: RichMark): List<RichMark> {
    if (mark in this) return this
    val place = indexOfLast { it.rank <= mark.rank } + 1
    return take(place) + mark + drop(place)
}

fun List<RichMark>.removing(look: Look): List<RichMark> = mapNotNull { it.without(setOf(look)) }

fun List<RichMark>.withoutLink(): List<RichMark> = filter { it.link == null }
