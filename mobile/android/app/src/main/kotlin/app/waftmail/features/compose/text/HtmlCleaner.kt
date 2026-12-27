package app.waftmail.features.compose.text

import app.waftmail.features.compose.text.HtmlNode.Attribute
import app.waftmail.features.compose.text.HtmlNode.Element

/**
 * Takes everything out of a piece of HTML that is not allowed. The text of a tag that has to go stays,
 * unless the tag holds no text for people, like `<script>`.
 */
class HtmlCleaner private constructor(
    private val tags: Set<String>, private val attributes: Set<String>,
    /** Data for programs (`data-…`, `aria-…`) stays. */
    private val keepsData: Boolean = false,
) {
    fun clean(html: String): String = if ('<' in html) cleanTree(html).innerHtml else html

    /** It is there to be written out again: nothing of it stands in a source. */
    fun cleanTree(html: String): HtmlTree {
        val root = HtmlNode(Element("body"))
        val leading = html.takeWhile { it == ' ' || it == '\n' || it == '\t' || it == '\r' }
        if (leading.isNotEmpty()) root.add(HtmlNode(HtmlNode.Text(leading)))
        HtmlTree(html).top.forEach { copy(it, root) }
        return HtmlTree("", root, 0, 0)
    }

    private fun copy(node: HtmlNode, to: HtmlNode) {
        var target = to
        when (val content = node.content) {
            HtmlNode.Hidden -> return
            is HtmlNode.Text -> to.add(HtmlNode(content))
            is Element -> if (content.name in tags) {
                val kept = content.attributes.mapNotNull { allowed(it, content.name) }
                if (content.name == "img" && (kept.none { it.name == "src" } || isInvisible(kept))) return
                target = to.add(HtmlNode(Element(content.name, kept)))
            } else if (content.name in withoutText) {
                return
            }
        }
        node.children.forEach { copy(it, target) }
    }

    private fun allowed(attribute: Attribute, tag: String): Attribute? {
        val name = attribute.name
        val value = HtmlText.trimmed(attribute.value)
        val lower = value.lowercase()
        if ("-->" in value || "--!>" in value || "]>" in value) return null
        if ("</" in lower && rawTags.any { "</$it" in lower }) return null
        if (isData(name)) return if (keepsData) Attribute(name, value) else null
        if (name !in attributes) return null
        val isFine = when (name) {
            "href" -> (tag == "a" || tag == "area") && isSafeLink(value)
            "src" -> lower.startsWith("https:") || lower.startsWith("http:") || lower.startsWith("data:image/")
            "style" -> return safeStyle(value).takeIf { it.isNotEmpty() }?.let { Attribute(name, it) }
            else -> true
        }
        return if (isFine) Attribute(name, value) else null
    }

    private fun isData(name: String): Boolean {
        val rest = name.drop(5)
        if (rest.isEmpty()) return false
        val isData = name.startsWith("data-")
        return (isData || name.startsWith("aria-")) &&
            rest.all { it == '-' || it == '_' || it in '0'..'9' || it in 'a'..'z' || isData && (it == '.' || it >= '\u00b7') }
    }

    /** A picture of one dot is there to count who reads the mail. */
    private fun isInvisible(attributes: List<Attribute>): Boolean {
        val sizes = attributes.filter { it.name == "width" || it.name == "height" }.mapNotNull { it.value.replace("px", "").toIntOrNull() }
        return sizes.size == 2 && sizes.all { it <= 1 }
    }

    /** A style without the parts that could cover the rest of the mail or load something odd. */
    private fun safeStyle(style: String): String = style.split(';').filter { declaration ->
        val lower = declaration.lowercase().filterNot(Char::isWhitespace)
        lower.isNotEmpty() && oddStarts.none(lower::startsWith) && oddParts.none { it in lower }
    }.joinToString("; ") { it.trim() }

    companion object {
        private val plainTags = setOf(
            "div", "span", "p", "br", "hr", "strong", "em", "u", "b", "i", "s", "del", "code", "pre", "blockquote", "ol", "ul",
            "li", "a", "table", "thead", "tbody", "tfoot", "tr", "td", "th", "h1", "h2", "h3", "h4", "h5", "h6",
        )
        private val plainAttributes = setOf("href", "colspan", "rowspan")

        /** The original under a reply. */
        val quote = HtmlCleaner(plainTags, plainAttributes, keepsData = true)

        /** An original that is moved into the text. */
        val inlineQuote = HtmlCleaner(
            setOf("p", "br", "strong", "em", "u", "b", "i", "s", "code", "pre", "blockquote", "ol", "ul", "li", "a", "h1", "h2", "h3", "h4"),
            setOf("href"), keepsData = true,
        )

        /** A forwarded mail: it keeps its looks and its pictures from the web, and nothing that acts. */
        val forward = HtmlCleaner(
            plainTags + setOf(
                "abbr", "address", "article", "aside", "big", "caption", "center", "cite", "col", "colgroup", "dd", "details", "dfn", "dl", "dt",
                "figcaption", "figure", "font", "footer", "header", "img", "ins", "kbd", "main", "mark", "nav", "q", "samp", "section", "small",
                "strike", "sub", "summary", "sup", "time", "tt", "var", "wbr",
            ),
            plainAttributes + setOf(
                "align", "alt", "bgcolor", "border", "cellpadding", "cellspacing", "color", "dir", "face", "height", "lang", "size", "span",
                "src", "start", "style", "title", "type", "valign", "width",
            ),
        )

        /** What the editor can show: pasted text and suggestions. */
        val editor = HtmlCleaner(
            setOf(
                "p", "br", "hr", "strong", "em", "u", "b", "i", "s", "del", "strike", "code", "pre", "blockquote", "ol", "ul", "li", "a",
                "h1", "h2", "h3", "h4", "h5", "h6", "div", "tr",
            ),
            setOf("href", "start"),
        )

        private val rawTags = listOf("style", "script", "title", "xmp", "textarea", "noscript", "iframe", "noembed", "noframes")
        private val oddStarts = listOf("position:", "behavior:", "-moz-binding")
        private val oddParts = listOf("expression(", "javascript:", "url(cid:")

        /** Tags whose content goes with them. */
        private val withoutText = setOf(
            "annotation-xml", "audio", "colgroup", "desc", "foreignobject", "head", "iframe", "math", "mi", "mn", "mo", "ms", "mtext", "noembed",
            "noframes", "noscript", "plaintext", "script", "selectedcontent", "style", "svg", "template", "thead", "title", "video", "xmp",
        )

        /** Links that open a page or a mail. One without `https:` counts, as it does in a page. */
        fun isSafeLink(link: String): Boolean {
            val address = link.filterNot { it == '\t' || it == '\n' || it == '\r' }.trimStart { it <= ' ' }
            val scheme = scheme.find(address)?.groupValues?.get(1) ?: return true
            return when (scheme.lowercase()) {
                "mailto" -> true
                "http", "https" -> {
                    val host = address.drop(scheme.length + 1).trimStart('/', '\\').takeWhile { it !in "/\\?#" }.substringAfterLast('@')
                    host.isNotEmpty() && host.none { it in " <>^|%" } && host.startsWith("[") == ("]" in host)
                }
                else -> false
            }
        }

        private val scheme = Regex("^([A-Za-z][A-Za-z0-9+.\\-]*):")
    }
}
