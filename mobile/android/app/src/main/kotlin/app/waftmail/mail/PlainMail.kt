package app.waftmail.mail

/**
 * Mail that came as text alone, as HTML for the mail page: paragraphs instead of lines, and what is
 * quoted from earlier mail marked as such.
 */
object PlainMail {
    /** The mail code keeps text-only mail in a `<pre>` of its own, or without any HTML. */
    fun isPlain(html: String) = html.isEmpty() || html.startsWith("<pre style=\"white-space:pre-wrap")

    fun html(text: String): String {
        val lines = text.replace("\r\n", "\n").split('\n')
        val history = historyStart(lines)
        val own = lines.subList(0, history)
        val width = own.filter { !isQuoted(it) }.maxOfOrNull { it.length } ?: 0
        return buildString {
            append("<div class=\"text\">").blocks(own, width).append("</div>")
            if (history < lines.size) append("<div class=\"text waftmail-quote-block\">").blocks(lines.subList(history, lines.size), 0).append("</div>")
        }
    }

    // Quoted mail

    private fun isQuoted(line: String) = line.startsWith('>')

    /**
     * Where the mail this one answers begins: at the line some programs put above it, or with the
     * quoted lines at the end and the words that introduce them.
     */
    private fun historyStart(lines: List<String>): Int {
        lines.indexOfFirst(::isDivider).let { if (it >= 0) return it }
        val last = lines.indexOfLast { it.isNotBlank() }
        if (last < 0 || !isQuoted(lines[last])) return lines.size
        var start = last
        while (start > 0 && (isQuoted(lines[start - 1]) || lines[start - 1].isBlank())) start -= 1
        if (start == 0 || lines[start - 1].trimEnd().lastOrNull() !in listOf(':', '：')) return start
        // "On Monday, Ana <ana@example.com> wrote:" may have been broken into two lines.
        val isComplete = lines[start - 1].any(Char::isDigit)
        val isBroken = !isComplete && start > 1 && lines[start - 2].isNotBlank() && lines[start - 2].any(Char::isDigit)
        return if (isBroken) start - 2 else start - 1
    }

    private fun isDivider(line: String) = line.length < 200 && line.trimStart().startsWith('-') && DIVIDER.containsMatchIn(line)

    private val DIVIDER = Regex(
        """^\s*-{2,}\s*(?:Original Message|Forwarded message|原始邮件|回复的原邮件|转发的邮件|转发邮件信息|Ursprüngliche Nachricht|Message d'origine|Mensaje original|元のメッセージ)\s*-{2,}""",
        RegexOption.IGNORE_CASE,
    )

    // Paragraphs

    private fun StringBuilder.blocks(lines: List<String>, width: Int): StringBuilder {
        val paragraph = ArrayList<String>()
        val quote = ArrayList<String>()
        fun finishParagraph() {
            if (paragraph.isNotEmpty()) append("<p>").joined(paragraph, width).append("</p>")
            paragraph.clear()
        }
        fun finishQuote() {
            if (quote.isNotEmpty()) append("<blockquote>").blocks(quote, 0).append("</blockquote>")
            quote.clear()
        }
        for (line in lines) {
            if (isQuoted(line)) {
                finishParagraph()
                quote += line.drop(1).removePrefix(" ")
            } else {
                finishQuote()
                if (line.isBlank()) finishParagraph() else paragraph += line
            }
        }
        finishParagraph()
        finishQuote()
        return this
    }

    /**
     * Old programs break lines at a fixed width. Where the next word would not have fitted, the break is
     * one of those, and the paragraph goes on.
     */
    private fun StringBuilder.joined(lines: List<String>, width: Int): StringBuilder {
        lines.forEachIndexed { n, line ->
            append(MailPage.escaped(line))
            val next = lines.getOrNull(n + 1) ?: return this
            val word = next.takeWhile { !it.isWhitespace() }
            val isBroken = width in 55..100 && line.length > 40 && line.length + 1 + word.length > width &&
                line.last().code < 128 && next.first().code < 128 && next.first().isLetter()
            append(if (isBroken) " " else "<br>")
        }
        return this
    }
}
