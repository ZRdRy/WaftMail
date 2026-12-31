package app.waftmail.mail

import app.waftmail.core.PreparedMail
import java.net.URLDecoder
import java.util.Base64

/** What the page of a message is made of. */
class MailContent(
    /** Safe HTML, from the mail code or made of plain text. */
    val html: String = "",
    /** The colours of the page it was written on. */
    val pageStyle: String = "",
    /** That page is of the kind that is laid out by the standard. */
    val isStandard: Boolean = false,
    val text: String = "",
    val remotePictures: Int = 0,
    val trackers: Int = 0,
    /** Quoted mail is all there is to it, so it is not folded away. */
    val isAllQuote: Boolean = false,
    /** The attached pictures the text shows, by their content ids. */
    val pictures: Set<String> = emptySet(),
    /** Those that were small enough to come along, as data URLs by attachment id. */
    val previews: Map<String, String> = emptyMap(),
) {
    companion object {
        private val ATTACHED = Regex("""["'(]\s*cid:([^"')\s>]+)""", RegexOption.IGNORE_CASE)

        fun plain(text: String): MailContent {
            val html = PlainMail.html(text)
            return MailContent(html, text = text, isAllQuote = html.startsWith("<div class=\"text\"></div>"))
        }

        fun of(mail: PreparedMail, text: String, previews: Map<String, String>) = MailContent(
            mail.html, mail.pageStyle, mail.isStandard, text, mail.remoteImages, mail.trackers,
            pictures = ATTACHED.findAll(mail.html).mapTo(HashSet()) { pictureName(it.groupValues[1]) },
            previews = previews,
        )

        /** Content ids are written with and without brackets, in any case, and escaped in addresses. */
        fun pictureName(id: String): String {
            val name = id.trim { it.isWhitespace() || it == '<' || it == '>' }
            return runCatching { URLDecoder.decode(name.replace("+", "%2B"), "UTF-8") }.getOrDefault(name).lowercase()
        }

        /** The bytes of a `data:` URL that holds a picture made of pixels. */
        fun bytes(url: String?): ByteArray? {
            if (url == null || !url.startsWith("data:image/") || url.startsWith("data:image/svg")) return null
            val comma = url.indexOf(',')
            if (comma < 0) return null
            return runCatching { Base64.getMimeDecoder().decode(url.substring(comma + 1)) }.getOrNull()
        }
    }
}
