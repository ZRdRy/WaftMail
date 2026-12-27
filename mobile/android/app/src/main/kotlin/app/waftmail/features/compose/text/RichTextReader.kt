package app.waftmail.features.compose.text

import app.waftmail.features.compose.text.LineStyle.Filler
import app.waftmail.features.compose.text.LineStyle.Kind

/**
 * Takes HTML apart into lines, the way a browser would lay it out. What the editor cannot show is kept as
 * HTML in its place.
 */
class RichTextReader private constructor(private val tree: HtmlTree) {
    private val lines = ArrayList<RichLine>()
    private var boxes = emptyList<RichBox>()
    private var marks = emptyList<RichMark>()

    /** Spaces and line ends count as they are written. */
    private var keepsSpace = false
    private var spans = ArrayList<RichSpan>()

    /** A space that only counts when something follows it, with the marks it was read under. */
    private var pendingSpace: List<RichMark>? = null

    // Elements

    private fun read(node: HtmlNode) {
        when (val content = node.content) {
            HtmlNode.Hidden -> {}
            is HtmlNode.Text -> add(content.text)
            is HtmlNode.Element -> readElement(node, content.name)
        }
    }

    private fun readElement(node: HtmlNode, name: String) {
        when (name) {
            "br" -> {
                pendingSpace = null
                append(RichSpan.BREAK.toString(), marks)
            }
            "hr" -> addWhole(node, Kind.Rule)
            in invisible -> {}
            in objects -> {
                addPendingSpace()
                spans += RichSpan(RichSpan.OBJECT.toString(), marks, tree.source(node))
            }
            in islands -> addWhole(node, Kind.Island)
            "ul", "menu", "dir" -> within(RichBox(RichBox.Kind.Bullets, tag(node)), node)
            "ol" -> within(RichBox(RichBox.Kind.Numbers(node.attribute("start")?.toIntOrNull() ?: 1), tag(node)), node)
            "li" -> readItem(node)
            "blockquote" -> within(RichBox(RichBox.Kind.Quote, tag(node)), node)
            "pre", "listing", "xmp", "plaintext" -> readCode(node)
            in blocks -> if (holdsBlocks(node)) within(RichBox(RichBox.Kind.Plain, tag(node)), node) else readLine(node, name)
            else -> readMark(node, name)
        }
    }

    private fun addWhole(node: HtmlNode, kind: Kind) {
        finishLooseLine()
        lines += RichLine(LineStyle(kind, boxes, RichTag(tree.source(node), ""), Filler.None))
    }

    private fun tag(node: HtmlNode) = RichTag(tree.tag(node), "</${node.name}>")

    private fun holdsBlocks(node: HtmlNode): Boolean = node.children.any { child ->
        val name = child.name
        name != null && (name in blocks || name in containers || name in islands || name !in objects && name !in invisible && holdsBlocks(child))
    }

    private fun readChildren(node: HtmlNode) {
        val before = keepsSpace
        val space = Css.value("white-space", node.attribute("style"))?.lowercase()
        if (space != null) keepsSpace = space.startsWith("pre") || space == "break-spaces"
        node.children.forEach(::read)
        keepsSpace = before
    }

    private fun within(box: RichBox, node: HtmlNode) {
        finishLooseLine()
        val outer = boxes
        boxes = outer + box
        readChildren(node)
        finishLooseLine()
        boxes = outer
    }

    private fun readLine(node: HtmlNode, name: String) {
        finishLooseLine()
        readChildren(node)
        val level = if (name in HtmlParser.headings) name[1].digitToInt() else null
        // An empty paragraph or heading is a line somebody left open. Other empty tags show nothing.
        if (spans.isEmpty() && name != "p" && level == null) pendingSpace = null else finishLine(level?.let(Kind::Heading) ?: Kind.Text, tag(node))
    }

    private fun readItem(node: HtmlNode) {
        finishLooseLine()
        val outer = boxes
        if (outer.lastOrNull()?.kind?.isList != true) boxes = outer + RichBox(RichBox.Kind.Bullets, RichTag("", ""))
        val count = lines.size
        val item = RichBox(RichBox.Kind.Item, tag(node))
        within(item, node)
        if (lines.size == count) lines += RichLine(LineStyle(boxes = boxes + item, tag = null, filler = Filler.None))
        boxes = outer
    }

    private fun readCode(node: HtmlNode) {
        finishLooseLine()
        // The old names mean the same, but would show the marks in their text as they are written.
        var tag = if (node.name == "pre") tag(node) else RichTag("pre")
        var content = node
        // `<pre><code>` is one box.
        val only = node.children.filter { it.name != null || it.text.isNotEmpty() }.singleOrNull()
        if (only?.name == "code") {
            content = only
            val code = tag(only)
            tag = RichTag(tag.open + code.open, code.close + tag.close)
        }
        val outer = boxes
        val before = keepsSpace
        boxes = outer + RichBox(RichBox.Kind.Code, tag)
        keepsSpace = true
        content.children.forEach(::read)
        finishLine(Kind.Text, null)
        keepsSpace = before
        boxes = outer
    }

    private fun readMark(node: HtmlNode, name: String) {
        val outer = marks
        marks = outer + mark(node, name)
        readChildren(node)
        marks = outer
    }

    private fun mark(node: HtmlNode, name: String): RichMark {
        val looks = mutableSetOf<Look>()
        when (name) {
            "b", "strong" -> looks += Look.Bold
            "i", "em", "cite", "dfn", "var" -> looks += Look.Italic
            "u", "ins" -> looks += Look.Underline
            "s", "strike", "del" -> looks += Look.Strike
            "code", "tt", "kbd", "samp" -> looks += Look.Code
        }
        val style = node.attribute("style")
        val weight = Css.value("font-weight", style)?.lowercase()
        if (weight == "bold" || weight == "bolder" || (weight?.toIntOrNull() ?: 0) >= 600) looks += Look.Bold
        val slant = Css.value("font-style", style)?.lowercase()
        if (slant == "italic" || slant == "oblique") looks += Look.Italic
        val decoration = (Css.value("text-decoration", style) ?: Css.value("text-decoration-line", style)).orEmpty().lowercase()
        if ("underline" in decoration && name != "a") looks += Look.Underline
        if ("line-through" in decoration) looks += Look.Strike
        return RichMark(
            tag(node), looks, if (name == "a") node.attribute("href") else null, Css.value("color", style) ?: if (name == "font") node.attribute("color") else null,
        )
    }

    // Text

    private fun add(text: String) {
        if (keepsSpace) return addAsWritten(text)
        var start = 0
        for (at in 0..text.length) {
            val isSpace = at < text.length && text[at].let { it == ' ' || it == '\n' || it == '\t' || it == '\r' || it == '\u000c' }
            if (at < text.length && !isSpace) {
                if (start == at) addPendingSpace()
                continue
            }
            if (start < at) append(text.substring(start, at), marks)
            if (isSpace && pendingSpace == null && spans.isNotEmpty() && spans.last().text.last() != RichSpan.BREAK) pendingSpace = marks
            start = at + 1
        }
    }

    private fun addAsWritten(text: String) {
        addPendingSpace()
        text.split('\n').forEachIndexed { index, part ->
            if (index > 0) if (boxes.lastOrNull()?.kind == RichBox.Kind.Code) finishLine(Kind.Text, null) else append(RichSpan.BREAK.toString(), marks)
            if (part.isNotEmpty()) append(part, marks)
        }
    }

    private fun addPendingSpace() {
        val marks = pendingSpace ?: return
        pendingSpace = null
        append(" ", marks)
    }

    private fun append(text: String, marks: List<RichMark>) {
        val last = spans.lastOrNull()
        if (last != null && last.html == null && last.marks == marks) spans[spans.size - 1] = last.copy(text = last.text + text) else spans += RichSpan(text, marks)
    }

    // Lines

    /** Ends text that stands between other tags without one of its own. */
    private fun finishLooseLine() {
        pendingSpace = null
        if (spans.isNotEmpty()) finishLine(Kind.Text, null)
    }

    private fun finishLine(kind: Kind, tag: RichTag?) {
        var filler = Filler.None
        if (boxes.lastOrNull()?.kind != RichBox.Kind.Code) {
            // The last `<br>` of a line only ends it.
            val end = spans.lastOrNull()
            if (end != null && end.text.last() == RichSpan.BREAK) {
                if (end.text.length == 1) spans.removeAt(spans.size - 1) else spans[spans.size - 1] = end.copy(text = end.text.dropLast(1))
                filler = if (spans.isEmpty()) Filler.WhenEmpty else Filler.Always
            }
            // A fixed space at the very end was typed as an ordinary one.
            val last = spans.lastOrNull()
            if (last != null && last.text.endsWith('\u00a0') && (spans.size > 1 || last.text.length > 1)) {
                spans[spans.size - 1] = last.copy(text = last.text.dropLast(1) + " ")
            }
        }
        lines += RichLine(LineStyle(kind, boxes, tag, filler), spans)
        spans = ArrayList()
        pendingSpace = null
    }

    companion object {
        fun read(html: String): RichText = HtmlTree(html).let { read(it, it.top) }

        fun read(tree: HtmlTree, nodes: List<HtmlNode>): RichText = RichTextReader(tree).run {
            nodes.forEach(::read)
            finishLooseLine()
            RichText(lines)
        }

        private val invisible = setOf(
            "script", "style", "title", "template", "head", "meta", "link", "base", "noscript", "noframes", "noembed", "datalist", "param", "source", "track",
        )

        /** Things that stand in the text like a letter. */
        private val objects = setOf(
            "img", "picture", "svg", "math", "canvas", "video", "audio", "iframe", "object", "embed", "applet", "input", "select", "textarea", "button",
            "progress", "meter", "keygen",
        )

        /** Things that stand between lines. */
        private val islands = setOf("table", "details", "dialog", "marquee", "map", "frameset")
        private val containers = setOf("ul", "ol", "menu", "dir", "li", "blockquote", "pre", "listing", "xmp", "plaintext", "hr")
        private val blocks = HtmlParser.headings + setOf(
            "p", "div", "address", "article", "aside", "center", "dd", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "header",
            "hgroup", "legend", "main", "nav", "search", "section", "summary", "tr", "td", "th", "tbody", "thead", "tfoot", "caption",
        )
    }
}
