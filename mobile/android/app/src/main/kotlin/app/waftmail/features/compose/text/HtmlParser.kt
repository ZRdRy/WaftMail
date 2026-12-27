package app.waftmail.features.compose.text

import app.waftmail.features.compose.text.HtmlNode.Attribute
import app.waftmail.features.compose.text.HtmlNode.Element
import app.waftmail.features.compose.text.HtmlNode.Hidden
import app.waftmail.features.compose.text.HtmlNode.Text

/**
 * Reads HTML the way browsers do: tags left open are closed, crossed ones are untangled, and nothing
 * that can be seen is lost.
 */
internal class HtmlParser(private val source: String) {
    private var at = 0
    private val root = HtmlNode(Element("body"), 0, source.length)

    /** The elements still open, outermost first. The first is the root. */
    private val open = arrayListOf(root)

    /**
     * Open tags like `<b>`, which carry on when another element closes them early. `null` marks the
     * start of a table cell, which they do not cross.
     */
    private val formatting = ArrayList<HtmlNode?>()

    /** Still before the body of a document: styles and titles there are not part of the mail. */
    private var isBeforeBody = true
    private var bodyStart = 0
    private var bodyEnd = source.length

    fun parse(): HtmlTree {
        while (at < source.length) if (source[at] != '<' || !readMarkup()) readText()
        close(1, source.length, source.length)
        return HtmlTree(source, root, bodyStart, bodyEnd)
    }

    // Pieces of the source

    private fun letter(offset: Int): Char = source.getOrElse(at + offset) { '\u0000' }

    private fun startsMarkup(index: Int): Boolean {
        if (source[index] != '<' || index + 1 >= source.length) return false
        val next = source[index + 1]
        return isLetter(next) || next == '/' || next == '!' || next == '?'
    }

    private fun text(from: Int, to: Int, decodes: Boolean = true): String {
        val text = HtmlText.withPlainLineEnds(source.substring(from, to)).replace("\u0000", "")
        return if (decodes) HtmlEntities.decode(text) else text
    }

    private fun readText() {
        val start = at
        do at++ while (at < source.length && !startsMarkup(at))
        addText(text(start, at), start)
    }

    /** Reads a tag or a comment. `false`: the `<` is an ordinary character. */
    private fun readMarkup(): Boolean {
        if (!startsMarkup(at)) return false
        val start = at
        if (letter(1) == '!' || letter(1) == '?') {
            skipHidden()
            if (!isBeforeBody) current.add(HtmlNode(Hidden, start, at))
            return true
        }
        val isEnd = letter(1) == '/'
        at += if (isEnd) 2 else 1
        if (!isLetter(letter(0))) {
            // `</>` is nothing, `</ x>` a comment.
            skipPast('>')
            return true
        }
        val nameStart = at
        while (at < source.length && !isSpace(source[at]) && source[at] != '/' && source[at] != '>') at++
        val name = source.substring(nameStart, at).lowercase()
        // A tag cut off by the end of the text is not one.
        val attributes = readAttributes() ?: return true
        if (isEnd) endTag(name, start) else startTag(name, attributes, start)
        return true
    }

    private fun skipPast(letter: Char) {
        while (at < source.length && source[at] != letter) at++
        at = minOf(at + 1, source.length)
    }

    private fun skipHidden() {
        if (letter(2) == '-' && letter(3) == '-') {
            at += 2
            do at++ while (at < source.length && !(source[at] == '>' && source[at - 1] == '-' && source[at - 2] == '-'))
            at = minOf(at + 1, source.length)
        } else {
            skipPast('>')
        }
    }

    /** The tag read last ends with a slash, like `<path/>`. */
    private var closesItself = false

    private fun readAttributes(): List<Attribute>? {
        val attributes = ArrayList<Attribute>()
        closesItself = false
        while (at < source.length) {
            val letter = source[at]
            if (letter == '>') {
                at++
                return attributes
            }
            closesItself = letter == '/'
            if (isSpace(letter) || letter == '/') {
                at++
                continue
            }
            val start = at
            do at++ while (at < source.length && !isSpace(source[at]) && source[at] !in "/=>")
            val name = source.substring(start, at).lowercase()
            val value = readAttributeValue()
            if (attributes.none { it.name == name }) attributes += Attribute(name, value)
        }
        return null
    }

    private fun readAttributeValue(): String {
        fun pastSpace(from: Int): Int = (from..<source.length).firstOrNull { !isSpace(source[it]) } ?: source.length
        val sign = pastSpace(at)
        if (sign >= source.length || source[sign] != '=') return ""
        at = pastSpace(sign + 1)
        if (at >= source.length) return ""
        val start = at
        val quote = source[at]
        if (quote != '"' && quote != '\'') {
            while (at < source.length && !isSpace(source[at]) && source[at] != '>') at++
            return text(start, at)
        }
        val end = source.indexOf(quote, start + 1).let { if (it < 0) source.length else it }
        at = minOf(end + 1, source.length)
        return text(start + 1, end)
    }

    /** Goes past what stands between a tag like `<style>` and its end, which is not HTML. */
    private fun skipRaw(name: String) {
        val end = source.indexOf("</$name", at, ignoreCase = true)
        at = if (end < 0) source.length else end
    }

    // Building

    private val current: HtmlNode get() = open.last()

    /** Puts a node where the writing is. What cannot stand in a table goes in front of it. */
    private fun place(node: HtmlNode, parent: HtmlNode? = null, belongsInTable: Boolean = false) {
        var target = parent ?: current
        // As in browsers, nesting has an end: what is deeper stands side by side.
        if (parent == null && open.size > DEEPEST) target = target.parent ?: target
        val table = if (!belongsInTable && target.name in tableParts) open.lastOrNull { it.name == "table" } else null
        val outer = table?.parent
        if (outer == null) {
            target.add(node)
            return
        }
        node.isMoved = true
        table.isMoved = true
        outer.add(node, outer.children.indexOf(table))
    }

    private fun addText(text: String, start: Int) {
        val isBlank = text.all(::isSpace)
        if (isBeforeBody) {
            if (isBlank) return
            startBody(start)
        }
        val node = HtmlNode(Text(text), start, at)
        if (!isBlank) bodyEnd = source.length
        if (isBlank && current.name in tableParts) {
            current.add(node)
            return
        }
        reopenFormatting()
        place(node)
    }

    private fun startBody(position: Int) {
        isBeforeBody = false
        bodyStart = position
        bodyEnd = source.length
    }

    private fun insert(name: String, attributes: List<Attribute> = emptyList(), start: Int, end: Int = start): HtmlNode {
        val node = HtmlNode(Element(name, attributes), start, end)
        place(node, belongsInTable = name in tableOnly)
        if (open.size > 2 * DEEPEST) close(open.size - 1, start, start)
        open += node
        return node
    }

    /**
     * Closes the elements from [index] in [open] on. The outermost ends with the tag that closed it, the
     * ones inside just before.
     */
    private fun close(index: Int, tagStart: Int, tagEnd: Int) {
        while (open.size > index) {
            val node = open.removeAt(open.size - 1)
            val isOutermost = open.size == index
            node.end = maxOf(node.start, if (isOutermost) tagEnd else tagStart)
            node.isClosed = isOutermost && tagEnd > tagStart
            if (node.name in cells) forgetFormatting(formatting.lastIndexOf(null))
        }
    }

    private fun forgetFormatting(from: Int) {
        if (from >= 0) formatting.subList(from, formatting.size).clear()
    }

    /** Where in [open] the nearest of [names] is, unless something it cannot reach through is nearer. */
    private fun scope(names: Set<String>, barriers: Set<String> = Companion.barriers): Int? {
        for (index in open.indices.reversed()) {
            val name = open[index].name
            if (name in names) return index
            if (index == 0 || name in barriers) return null
        }
        return null
    }

    private fun closeTo(index: Int?, tagStart: Int, tagEnd: Int) {
        if (index != null) close(index, tagStart, tagEnd)
    }

    // Tags

    private fun startTag(name: String, attributes: List<Attribute>, start: Int) {
        if (isBeforeBody) {
            when (name) {
                "html", "head", "meta", "link", "base" -> return
                "style", "script", "title", "noscript", "template" -> return skipRaw(name)
                "body" -> return startBody(at)
                else -> startBody(start)
            }
        }
        if (name == "html" || name == "head" || name == "body") return
        bodyEnd = source.length
        val drawing = open.indexOfFirst { it.name in drawings }
        if (drawing >= 0) {
            if (name in leavesDrawings && scope(setOf("foreignobject", "desc", "annotation-xml"), drawings) == null) {
                close(drawing, start, start)
            } else {
                insert(name, attributes, start, at)
                if (closesItself) close(open.size - 1, at, at)
                return
            }
        }
        makeRoom(name, start)
        if (name in tableOnly && scope(setOf("table"), emptySet()) == null) return
        if (name == "a") {
            val link = recentFormatting().firstOrNull { it.name == "a" }
            if (link != null) {
                endFormatting("a", start, start)
                formatting.removeAll { it === link }
                open.removeAll { it === link }
            }
        }
        if (name !in special || name in inlineSpecial) reopenFormatting()
        val node = insert(name, attributes, start, at)
        if (name in formattingTags) rememberFormatting(node)
        if (name in cells) formatting += null
        when (name) {
            in HtmlNode.voidTags -> close(open.size - 1, at, at)
            "svg" -> if (closesItself) close(open.size - 1, at, at)
            in HtmlNode.rawTextTags, "title", "textarea" -> {
                val from = at
                skipRaw(name)
                if (at > from) node.add(HtmlNode(Text(text(from, at, decodes = name !in HtmlNode.rawTextTags)), from, at))
            }
            "pre", "listing" -> if (letter(0) == '\n') at++ else if (letter(0) == '\r') at += if (letter(1) == '\n') 2 else 1
        }
    }

    /** Closes what cannot contain the tag that comes now, and opens what it cannot do without. */
    private fun makeRoom(name: String, start: Int) {
        fun closeBelow(names: Set<String>): Boolean {
            val index = scope(names, emptySet()) ?: return false
            close(index + 1, start, start)
            return true
        }
        if (name in closesParagraph) closeTo(scope(setOf("p"), barriers + "button"), start, start)
        when (name) {
            in headings -> if (current.name in headings) close(open.size - 1, start, start)
            "li" -> closeEntry(setOf("li"), start)
            "dd", "dt" -> closeEntry(setOf("dd", "dt"), start)
            "table" -> if (current.name in tableParts) closeTo(scope(setOf("table"), emptySet()), start, start)
            "caption", "colgroup", "tbody", "thead", "tfoot" -> closeBelow(setOf("table"))
            "col" -> if (current.name != "colgroup" && closeBelow(setOf("table"))) insert("colgroup", start = start)
            "tr" -> if (closeBelow(sections) && current.name == "table") insert("tbody", start = start)
            "td", "th" -> if (closeBelow(sections + "tr")) {
                if (current.name == "table") insert("tbody", start = start)
                if (current.name != "tr") insert("tr", start = start)
            }
        }
    }

    private fun closeEntry(same: Set<String>, start: Int) {
        for (index in open.indices.reversed()) {
            val name = open[index].name
            if (index == 0) return
            if (name in same) return close(index, start, start)
            if (name in special && name != "address" && name != "div" && name != "p") return
        }
    }

    private fun endTag(name: String, start: Int) {
        if (name == "p" || name == "br") {
            val drawing = open.indexOfFirst { it.name in drawings }
            if (drawing >= 0) close(drawing, start, start)
        }
        when (name) {
            "body", "html" -> if (!isBeforeBody) bodyEnd = minOf(start, bodyEnd)
            "head" -> {}
            "br" -> startTag("br", emptyList(), start)
            "p" -> {
                val index = scope(setOf("p"), barriers + "button")
                if (index != null) {
                    close(index, start, at)
                } else if (!isBeforeBody) {
                    // A `</p>` without a beginning is an empty paragraph.
                    insert("p", start = start, end = at).isMoved = true
                    close(open.size - 1, at, at)
                }
            }
            in headings -> closeTo(scope(headings), start, at)
            "li" -> closeTo(scope(setOf("li"), barriers + setOf("ol", "ul")), start, at)
            in tableOnly, "table" -> closeTo(scope(setOf(name), setOf("table")), start, at)
            in formattingTags -> endFormatting(name, start, at)
            in special -> closeTo(scope(setOf(name)), start, at)
            else -> endOther(name, start, at)
        }
    }

    private fun endOther(name: String, tagStart: Int, tagEnd: Int) {
        for (index in open.indices.reversed()) {
            if (index == 0) return
            if (open[index].name == name) return close(index, tagStart, tagEnd)
            if (open[index].name in special) return
        }
    }

    // Formatting that crosses other tags

    /** Those since the last table cell began, the latest first. */
    private fun recentFormatting(): Sequence<HtmlNode> = formatting.asReversed().asSequence().takeWhile { it != null }.filterNotNull()

    private fun rememberFormatting(node: HtmlNode) {
        val same = recentFormatting().filter { it.content == node.content }.toList()
        if (same.size >= 3) formatting.removeAt(formatting.indexOfFirst { it === same.last() })
        formatting += node
    }

    /** Opens again what another element closed too early: after `<p><b>a</p>`, `b` is still on. */
    private fun reopenFormatting() {
        val last = formatting.lastOrNull() ?: return
        if (last in open) return
        if (open.size > 2 * DEEPEST) return formatting.clear()
        var first = formatting.size - 1
        while (first > 0 && formatting[first - 1].let { it != null && it !in open }) first--
        for (index in first..<formatting.size) {
            val copy = copy(formatting[index] ?: continue)
            place(copy)
            open += copy
            formatting[index] = copy
        }
    }

    private fun copy(node: HtmlNode): HtmlNode = HtmlNode(node.content, at, at).apply { isMoved = true }

    private fun move(node: HtmlNode, to: HtmlNode) {
        node.parent?.children?.remove(node)
        node.isMoved = true
        place(node, to)
    }

    /**
     * Ends a tag like `</b>`, also where it crosses other elements (`<b><p>a</b>b</p>`): the procedure
     * every browser follows, step by step.
     */
    private fun endFormatting(name: String, tagStart: Int, tagEnd: Int) {
        if (current.name == name && current !in formatting) return close(open.size - 1, tagStart, tagEnd)
        repeat(8) {
            val element = recentFormatting().firstOrNull { it.name == name } ?: return endOther(name, tagStart, tagEnd)
            val stacked = open.lastIndexOf(element)
            if (stacked < 0) {
                formatting.remove(element)
                return
            }
            if (scope(setOf(name)) == null) return
            val block = open.subList(stacked + 1, open.size).firstOrNull { it.name in special }
            if (block == null) {
                close(stacked, tagStart, tagEnd)
                formatting.remove(element)
                return
            }
            var bookmark = formatting.indexOf(element)
            var last: HtmlNode = block
            var index = open.indexOf(block)
            var steps = 0
            while (true) {
                steps++
                index--
                val inner = open[index]
                if (inner === element) break
                var listed = formatting.indexOf(inner)
                if (steps > 3 && listed >= 0) {
                    formatting.removeAt(listed)
                    if (listed < bookmark) bookmark--
                    listed = -1
                }
                if (listed < 0) {
                    open.removeAt(index)
                    continue
                }
                val copy = copy(inner)
                formatting[listed] = copy
                open[index] = copy
                if (last === block) bookmark = listed + 1
                move(last, copy)
                last = copy
            }
            move(last, open[stacked - 1])
            val copy = copy(element)
            block.children.forEach(copy::add)
            block.children.clear()
            block.isMoved = true
            block.add(copy)
            val listed = formatting.indexOf(element)
            if (listed >= 0) {
                formatting.removeAt(listed)
                if (listed < bookmark) bookmark--
            }
            formatting.add(minOf(bookmark, formatting.size), copy)
            element.end = maxOf(element.start, tagStart)
            open.remove(element)
            open.add(open.indexOf(block) + 1, copy)
        }
    }

    companion object {
        private const val DEEPEST = 300

        private fun isSpace(letter: Char) = letter == ' ' || letter == '\n' || letter == '\t' || letter == '\r' || letter == '\u000c'
        private fun isLetter(letter: Char) = letter in 'a'..'z' || letter in 'A'..'Z'

        val headings = setOf("h1", "h2", "h3", "h4", "h5", "h6")
        private val formattingTags = setOf("a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u")
        private val tableOnly = setOf("caption", "col", "colgroup", "tbody", "td", "tfoot", "th", "thead", "tr")
        private val tableParts = setOf("table", "tbody", "tfoot", "thead", "tr")
        private val sections = setOf("table", "tbody", "thead", "tfoot")
        private val cells = setOf("td", "th", "caption")
        private val drawings = setOf("svg", "math")

        /** Elements a closing tag cannot reach through. */
        private val barriers = setOf("applet", "caption", "html", "marquee", "object", "table", "td", "template", "th")
        private val closesParagraph = headings + setOf(
            "address", "article", "aside", "blockquote", "center", "details", "dialog", "dd", "dir", "div", "dl", "dt", "fieldset",
            "figcaption", "figure", "footer", "form", "header", "hgroup", "hr", "li", "listing", "main", "menu", "nav", "ol", "p",
            "plaintext", "pre", "search", "section", "summary", "ul", "xmp",
        )
        private val special = closesParagraph + tableOnly + setOf(
            "applet", "area", "base", "basefont", "bgsound", "body", "br", "button", "embed", "frame", "frameset", "head", "html",
            "iframe", "img", "input", "keygen", "link", "marquee", "meta", "noembed", "noframes", "noscript", "object", "param",
            "script", "select", "source", "style", "table", "template", "textarea", "title", "track", "wbr",
        )
        private val inlineSpecial = setOf("img", "br", "input", "area", "embed", "wbr", "button")

        /** Tags that end a drawing (`<svg>`) they are found in. */
        private val leavesDrawings = headings + setOf(
            "b", "big", "blockquote", "body", "br", "center", "code", "dd", "div", "dl", "dt", "em", "embed", "head", "hr", "i", "img",
            "li", "listing", "menu", "meta", "nobr", "ol", "p", "pre", "ruby", "s", "small", "span", "strong", "strike", "sub", "sup",
            "table", "tt", "u", "ul", "var",
        )
    }
}
