package app.waftmail.features.compose.text

/** HTML as plain text, and plain text as HTML. */
object HtmlText {
    private val blocks = setOf("p", "div", "tr", "li", "blockquote", "pre", "hr", "h1", "h2", "h3", "h4", "h5", "h6")

    /** The text people see: a line for each block, at most one empty line between them. */
    fun readable(html: String): String = if ('<' in html || '&' in html) readable(HtmlTree(html)) else tidy(html)

    fun readable(tree: HtmlTree): String = tidy(buildString { tree.top.forEach { write(it) } })

    private fun StringBuilder.write(node: HtmlNode) {
        when (val content = node.content) {
            HtmlNode.Hidden -> {}
            is HtmlNode.Text -> append(content.text)
            is HtmlNode.Element -> {
                if (content.name == "br") {
                    append('\n')
                    return
                }
                val isBlock = content.name in blocks
                if (isBlock) endLine()
                node.children.forEach { write(it) }
                if (content.name == "td" || content.name == "th") {
                    if (node.nextElement() != null) append(' ')
                } else if (isBlock) {
                    endLine()
                }
            }
        }
    }

    private fun StringBuilder.endLine() {
        if (isNotEmpty() && last() != '\n') append('\n')
    }

    private fun tidy(text: String): String {
        val out = StringBuilder(text.length)
        val spaces = StringBuilder()
        var breaks = 0
        for (letter in text) {
            when (letter) {
                ' ', '\t' -> {
                    spaces.append(letter)
                    continue
                }
                '\n' -> if (++breaks <= 2) out.append(letter)
                else -> {
                    out.append(spaces).append(letter)
                    breaks = 0
                }
            }
            spaces.clear()
        }
        return trimmed(out.toString())
    }

    fun withPlainLineEnds(text: String): String = if ('\r' in text) text.replace("\r\n", "\n").replace('\r', '\n') else text

    /** What counts as space at the ends of a text in mail written by the computer. */
    fun isSpace(letter: Char): Boolean = when (letter) {
        in '\t'..'\r', ' ', '\u00a0', '\u1680', in '\u2000'..'\u200a', '\u2028', '\u2029', '\u202f', '\u205f', '\u3000', '\ufeff' -> true
        else -> false
    }

    fun trimmed(text: String): String = text.trim(::isSpace)
    fun trimmedEnd(text: String): String = text.trimEnd(::isSpace)

    fun escape(text: String): String = text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace("\"", "&quot;")
    fun escapeQuote(text: String): String = escape(text).replace("'", "&#39;")

    private val paragraphEnd = Regex("\n{2,}")

    /** Plain text as paragraphs, one for each group of lines. */
    fun paragraphs(text: String): String {
        val whole = trimmedEnd(withPlainLineEnds(text))
        if (trimmed(whole).isEmpty()) return ""
        // A line end at the very beginning is an empty paragraph, as the computer writes it.
        return whole.split(paragraphEnd).joinToString("") { group -> group.split('\n').joinToString("<br>", "<p>", "</p>", transform = ::escapeQuote) }
    }
}
