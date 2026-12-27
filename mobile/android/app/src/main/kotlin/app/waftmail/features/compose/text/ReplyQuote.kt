package app.waftmail.features.compose.text

import app.waftmail.R
import app.waftmail.core.MessageDetail
import app.waftmail.core.Participant
import app.waftmail.ui.text
import java.time.Instant
import java.time.ZoneId
import java.time.ZonedDateTime

/**
 * The mail that is answered or forwarded, as it stands under the new text. The computer reads and writes
 * the same HTML, so a draft keeps its original on every device.
 */
data class ReplyQuote(
    /** Who wrote when. */
    val attribution: String, val html: String, val text: String,
) {
    /** The block under the text of a message. */
    val block: String
        get() = "<div class=\"gmail_quote\" $MARKER=\"1\" style=\"margin-top:16px\">" +
            "<div class=\"gmail_attr\" $TITLE=\"1\" style=\"margin-bottom:6px;color:#6e6e73;font-size:12.5px\">${HtmlText.escapeQuote(attribution)}</div>" +
            "<blockquote type=\"cite\" $BODY=\"1\" style=\"margin:0 0 0 0.8ex;border-left:2px solid #d1d5db;padding-left:1ex\">$html</blockquote></div>"

    /** The same in a plain text mail. */
    val plainText: String
        get() {
            val lines = HtmlText.trimmedEnd(HtmlText.withPlainLineEnds(text)).split('\n').map { if (it.isEmpty()) ">" else "> $it" }
            return (listOf(attribution).filter { it.isNotEmpty() } + lines).joinToString("\n")
        }

    /** The original as ordinary paragraphs, to be moved into the text. */
    val asParagraphs: String
        get() {
            val tree = HtmlTree(html)
            val all = tree.elements.toList()
            for (cell in all.filter { it.name in cells }) if (cell.nextElement()?.name in cells) cell.add(HtmlNode(HtmlNode.Text(" · ")))
            for (block in all) if (block.name == "tr" || block.name == "div") block.content = HtmlNode.Element("p")
            val inner = HtmlText.trimmed(HtmlCleaner.inlineQuote.clean(tree.innerHtml)).ifEmpty { HtmlText.paragraphs(text) }
            return (if (attribution.isEmpty()) "" else "<p>${HtmlText.escape(attribution)}</p>") + "<blockquote>$inner</blockquote>"
        }

    companion object {
        const val MARKER = "data-waftmail-reply-quote"
        private const val TITLE = "data-waftmail-quote-attr"
        private const val BODY = "data-waftmail-quote-body"
        private val cells = setOf("td", "th")

        /** `null` when there is nothing to quote. */
        fun of(message: MessageDetail, cleaner: HtmlCleaner = HtmlCleaner.quote, attribution: String = whoWroteWhen(message)): ReplyQuote? =
            clean(message.htmlBody, message.textBody, cleaner)?.copy(attribution = attribution)

        fun append(block: String, text: String): String {
            val body = HtmlText.trimmedEnd(text)
            return if (body.isEmpty()) block else "$body\n\n$block"
        }

        /** The original in a saved draft: [node] is the element that holds it. */
        fun read(node: HtmlNode): ReplyQuote? {
            if (node.attribute(MARKER) != "1") return null
            val body = node.elements.firstOrNull { it.name == "blockquote" && it.attribute(BODY) == "1" } ?: return null
            val title = node.elements.firstOrNull { it.attribute(TITLE) == "1" }?.text.orEmpty()
            return clean(body.innerHtml, "", HtmlCleaner.forward)?.copy(attribution = HtmlText.trimmed(title))
        }

        /**
         * The original without what does not belong in an answer, and its text. Without readable HTML, the
         * text version of the mail stands in.
         */
        private fun clean(html: String, text: String, cleaner: HtmlCleaner): ReplyQuote? {
            val plain = HtmlText.trimmed(text)
            val tree = cleaner.cleanTree(html)
            val readable = HtmlText.readable(tree)
            if (readable.isEmpty() && tree.elements.none { it.name == "img" }) return if (plain.isEmpty()) null else ReplyQuote("", HtmlText.paragraphs(plain), plain)
            return ReplyQuote("", tree.innerHtml, plain.ifEmpty { readable })
        }

        fun whoWroteWhen(
            message: MessageDetail, language: String = text(R.string.language), zone: ZoneId = ZoneId.systemDefault(),
            wrote: (String, String) -> String = { date, sender -> text(R.string.on_wrote, date, sender) },
        ): String {
            val sender = sender(message.from)
            if (message.date <= 0) return if (sender.isEmpty()) "" else "$sender:"
            return wrote(date(Instant.ofEpochMilli(message.date).atZone(zone), language), sender)
        }

        private fun sender(person: Participant): String {
            val name = HtmlText.trimmed(person.name)
            val email = HtmlText.trimmed(person.email)
            return if (name.isNotEmpty() && email.isNotEmpty() && !name.equals(email, ignoreCase = true)) "$name <$email>" else email.ifEmpty { name }
        }

        fun date(date: ZonedDateTime, language: String): String {
            fun two(number: Int) = number.toString().padStart(2, '0')
            val hour = date.hour
            val time = "${two(hour)}:${two(date.minute)}"
            val time12 = "${two(if (hour % 12 == 0) 12 else hour % 12)}:${two(date.minute)}"
            fun month(names: String) = names.split(' ')[date.monthValue - 1]
            return when {
                language.startsWith("zh-Hant") || language.startsWith("zh-TW") || language.startsWith("zh-HK") -> {
                    val period = when (hour) {
                        in 0..4 -> "凌晨"
                        in 5..7 -> "清晨"
                        in 8..11 -> "上午"
                        12 -> "中午"
                        in 13..18 -> "下午"
                        else -> "晚上"
                    }
                    "${date.year}年${date.monthValue}月${date.dayOfMonth}日 $period$time12"
                }
                language.startsWith("zh") || language.startsWith("ja") -> "${date.year}年${date.monthValue}月${date.dayOfMonth}日 $time"
                language.startsWith("fr") -> "${date.dayOfMonth} ${month("janv. févr. mars avr. mai juin juil. août sept. oct. nov. déc.")} ${date.year} à $time"
                language.startsWith("es") -> "${date.dayOfMonth} ${month("ene feb mar abr may jun jul ago sept oct nov dic")} ${date.year}, $time"
                else -> "${month("Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec")} ${date.dayOfMonth}, ${date.year} at $time12 ${if (hour < 12) "AM" else "PM"}"
            }
        }
    }
}
