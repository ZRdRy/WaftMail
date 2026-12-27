package app.waftmail.features.compose.text

/** One element, text or comment. It knows where it stands in the source, so that it can be kept exactly as it was written. */
class HtmlNode(var content: Content, val start: Int = 0, end: Int = 0) {
    sealed interface Content
    data class Element(val name: String, val attributes: List<Attribute> = emptyList()) : Content
    data class Text(val text: String) : Content

    /** A comment or a declaration: nothing to see. */
    data object Hidden : Content

    data class Attribute(val name: String, val value: String)

    var parent: HtmlNode? = null
    val children = ArrayList<HtmlNode>()

    /** Its end in the source, with its end tag, and that of its opening tag. */
    var end = end
    val tagEnd = end

    /** Not where it was written, or without something that was written in it: browsers move misplaced tags. */
    var isMoved = false

    /** Has an end tag of its own. */
    var isClosed = false

    val name: String? get() = (content as? Element)?.name
    val attributes: List<Attribute> get() = (content as? Element)?.attributes.orEmpty()

    fun attribute(name: String): String? = attributes.firstOrNull { it.name == name }?.value

    /** The elements inside, in the order they are written. */
    val elements: Sequence<HtmlNode> get() = children.asSequence().filter { it.name != null }.flatMap { sequenceOf(it) + it.elements }

    /** All text inside, tags left out. */
    val text: String get() = (content as? Text)?.text ?: children.joinToString("") { it.text }

    fun add(node: HtmlNode, at: Int = children.size): HtmlNode {
        node.parent = this
        children.add(at, node)
        return node
    }

    fun nextElement(): HtmlNode? {
        val siblings = parent?.children ?: return null
        return (siblings.indexOf(this) + 1..siblings.lastIndex).firstNotNullOfOrNull { at -> siblings[at].takeIf { it.name != null } }
    }

    /** Whether all of it was written before [position], or after it. */
    fun standsBefore(position: Int): Boolean = if (name == null) end <= position else start <= position && children.all { it.standsBefore(position) }
    fun standsAfter(position: Int): Boolean = start >= position && children.all { it.standsAfter(position) }

    /** It is in one piece in the source. */
    val isWhole: Boolean
        get() = !isMoved && (name == null || isClosed || name in voidTags || name in closedByOthers) && children.all { it.isWhole }

    val html: String get() = buildString { writeTo(this) }
    val innerHtml: String get() = buildString { children.forEach { it.writeTo(this) } }

    private fun writeTo(out: StringBuilder) {
        when (val content = content) {
            Hidden -> {}
            is Text -> out.append(if (parent?.name in rawTextTags) content.text else escape(content.text))
            is Element -> {
                out.append(tag(content.name, content.attributes))
                if (content.name in voidTags) return
                children.forEach { it.writeTo(out) }
                out.append("</").append(content.name).append('>')
            }
        }
    }

    companion object {
        val voidTags = setOf("area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "meta", "param", "source", "track", "wbr")
        val rawTextTags = setOf("script", "style", "xmp", "iframe", "noembed", "noframes", "plaintext")

        /** Tags that are complete without an end tag. */
        private val closedByOthers =
            setOf("p", "li", "dt", "dd", "tr", "td", "th", "tbody", "thead", "tfoot", "colgroup", "caption", "option", "optgroup", "rt", "rp")

        fun tag(name: String, attributes: List<Attribute>): String =
            attributes.joinToString("", "<$name", ">") { " ${it.name}=\"${escape(it.value).replace("\"", "&quot;")}\"" }

        fun escape(text: String): String = text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace("\u00a0", "&nbsp;")
    }
}

/** A piece of HTML as a tree. */
class HtmlTree(
    val source: String, val root: HtmlNode,
    /** The part of the source that is the body, when it is a whole document. */
    val bodyStart: Int, val bodyEnd: Int,
) {
    val top: List<HtmlNode> get() = root.children
    val elements: Sequence<HtmlNode> get() = root.elements
    val innerHtml: String get() = root.innerHtml

    /** [node] as it was written, or written anew when it is not in one piece in the source. */
    fun source(node: HtmlNode): String = if (node.isWhole) source.substring(node.start, node.end) else node.html

    /** Its opening tag as it was written. */
    fun tag(node: HtmlNode): String =
        if (node.isMoved) HtmlNode.tag(node.name.orEmpty(), node.attributes) else source.substring(node.start, node.tagEnd)
}

fun HtmlTree(html: String): HtmlTree = HtmlParser(html).parse()

/** Styles written on a tag. */
object Css {
    /** The last value of a [property] in a `style` attribute. */
    fun value(property: String, style: String?): String? {
        for (declaration in style.orEmpty().split(';').asReversed()) {
            val colon = declaration.indexOf(':')
            if (colon < 0 || declaration.substring(0, colon).trim().lowercase() != property) continue
            return declaration.substring(colon + 1).trim().ifEmpty { null }
        }
        return null
    }
}
