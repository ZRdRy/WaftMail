package app.waftmail.features.compose.text

/** A message's HTML taken apart: the text to edit, the signature, and what stays as it is. */
data class ComposeBody(
    val text: RichText = RichText(), val signature: String? = null,
    /** The mail that is answered or forwarded, under the text. */
    val original: KeptOriginal? = null,
    /** What stands around the content of a whole document. */
    private val prefix: String = "", private val suffix: String = "",
    /** Styles written among the text. */
    private val styles: String = "",
    /** The text as it was read, and its HTML. As long as nobody touches it, it goes back as it came. */
    private val source: Pair<RichText, String>? = null,
) {
    val html: String
        get() = prefix + (if (source?.first == text) source.second else styles + text.html) + Signature.html(signature) + original?.html.orEmpty() + suffix

    /** For the plain version of the mail. */
    val plainText: String
        get() {
            val body = listOf(text.plainText, signature.orEmpty()).filter { it.isNotEmpty() }.joinToString("\n\n")
            return if (original == null) body else ReplyQuote.append(original.plainText, body)
        }

    companion object {
        fun of(html: String): ComposeBody {
            val tree = HtmlTree(html)
            var top = tree.top
            var end = tree.bodyEnd
            var original: KeptOriginal? = null
            KeptOriginal.start(tree)?.let { start ->
                val split = split(top, start) ?: return@let
                original = KeptOriginal.of(html.substring(split, end), top.drop(start))
                top = top.take(start)
                end = split
            }
            var signature: String? = null
            Signature.find(top)?.let { found ->
                val split = split(top, top.size - Signature.NODES) ?: return@let
                signature = found
                top = top.dropLast(Signature.NODES)
                end = split
            }
            val text = RichTextReader.read(tree, top)
            val styles = top.flatMap { sequenceOf(it) + it.elements }.filter { it.name == "style" }.joinToString("") { it.html }
            return ComposeBody(text, signature, original, html.take(tree.bodyStart), html.drop(tree.bodyEnd), styles, text to html.substring(tree.bodyStart, end))
        }

        /**
         * Where the source can be cut in front of an outermost node. Where tags are crossed so badly that
         * text of one part was written in the other, it cannot.
         */
        private fun split(top: List<HtmlNode>, index: Int): Int? {
            val position = top[index].start
            return position.takeIf { top.take(index).all { it.standsBefore(position) } && top.drop(index).all { it.standsAfter(position) } }
        }
    }
}

/**
 * The part of a message under the text that is not edited here: a quoted or forwarded mail. It is sent as
 * it is, letter for letter.
 */
data class KeptOriginal(
    val html: String, val plainText: String,
    private val quote: ReplyQuote,
) {
    constructor(quote: ReplyQuote) : this(quote.block, quote.plainText, quote)

    /** Who wrote when, if the original says so. */
    val title: String get() = quote.attribution

    /** What it looks like when it is unfolded, without the line that says who wrote it. */
    val content: String get() = quote.html

    /** The original as ordinary lines of the text. */
    val asText: RichText get() = RichTextReader.read(quote.asParagraphs)

    companion object {
        fun of(html: String, nodes: List<HtmlNode>): KeptOriginal {
            val quote = nodes.filter { it.name != null }.singleOrNull()?.let(ReplyQuote::read)
            if (quote != null) return KeptOriginal(html, quote.plainText, quote)
            val text = HtmlText.readable(html)
            return KeptOriginal(html, text, ReplyQuote("", HtmlCleaner.forward.clean(html), text))
        }

        /** Where the original starts among the outermost nodes: it is the last thing in the mail. */
        fun start(tree: HtmlTree): Int? {
            val rest = tree.top.indexOfFirst { it.attribute("id") in restMarkers }
            if (rest >= 0) return rest
            var start: Int? = null
            for ((index, node) in tree.top.withIndex().reversed()) if (isOriginal(node)) start = index else if (!isBlank(node)) break
            return start
        }

        private fun isOriginal(node: HtmlNode): Boolean = node.name != null && (
            node.attribute(ReplyQuote.MARKER) == "1" || node.name == "blockquote" && node.attribute("type")?.lowercase() == "cite" ||
                node.attribute("class").orEmpty().split(spaces).any { it in quoteClasses }
            )

        private fun isBlank(node: HtmlNode): Boolean = HtmlText.trimmed(node.text).isEmpty() && (node.name == "br" || node.elements.all { it.name == "br" })

        private val spaces = Regex("\\s+")

        /** How other mail programs mark the original. */
        private val quoteClasses = setOf(
            "gmail_quote", "gmail_quote_container", "gmail_extra", "yahoo_quoted", "moz-cite-prefix", "moz-forward-container", "protonmail_quote",
            "OutlookMessageHeader", "zmail_extra",
        )

        /** After an element with one of these ids everything belongs to the original. */
        private val restMarkers = setOf("divRplyFwdMsg", "appendonsend", "isReplyContent", "isForwardContent")
    }
}

/** The signature at the end of the text. It stands in the mail the way the computer writes it. */
object Signature {
    private const val STYLE = "color:#6e6e73;font-size:13px;"

    /** Two line ends and the block after them. */
    const val NODES = 3

    fun html(signature: String?): String =
        if (signature.isNullOrEmpty()) "" else signature.split('\n').joinToString("<br/>", "<br/><br/><div style=\"$STYLE\">", "</div>", transform = HtmlText::escape)

    /** The signature at the end of [nodes]. */
    fun find(nodes: List<HtmlNode>): String? {
        val block = nodes.lastOrNull()
        if (nodes.size < NODES || block?.name != "div" || block.attribute("style") != STYLE) return null
        if (nodes.takeLast(NODES).dropLast(1).any { it.name != "br" }) return null
        if (block.children.any { it.content !is HtmlNode.Text && it.name != "br" }) return null
        return block.children.joinToString("") { if (it.name == "br") "\n" else it.text }.ifEmpty { null }
    }
}
