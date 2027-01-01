package app.waftmail.mail

import app.waftmail.R
import app.waftmail.core.CoreJson
import app.waftmail.stores.app
import app.waftmail.ui.text
import java.security.SecureRandom
import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient

/**
 * The document a mail body is shown in: its HTML (already made safe by the mail code) with our style
 * sheet, under a policy that runs no script but ours and loads nothing but what the app hands out. The
 * values go to `mail-page.js`, which lays it out. Scripts and style are those of the iPhone app.
 */
@Serializable
data class MailPage(
    val isDark: Boolean = false,
    /** Designed mail turns dark as well, instead of keeping its white sheet. */
    val darkens: Boolean = true,
    val showsRemote: Boolean = false,
    /** Quoted history is in view from the start. */
    val opensQuotes: Boolean = false,
    /** Those parts of it that the reader opened, by their numbers. */
    val openQuotes: List<Int> = emptyList(),
    /** One of two pages beside each other, the mail as it was written and its translation. */
    val isBeside: Boolean = false,
    /** Room at both sides of a letter, which a designed mail uses. */
    val bleed: Double = 0.0,
    /** Comes back with every message of the page. */
    val id: Int = 0,
    val pictureLabel: String = text(R.string.image),
    val quoteLabel: String = text(R.string.show_quoted_text),
    /** In percent. The web view does it, see [MailWebView]. */
    @Transient val textSize: Int = 100,
    /** Our own HTML above the mail, for paper. */
    @Transient val heading: String = "",
) {
    /** [style] is that of the page the mail was written on, and [isStandard] its kind. */
    fun document(html: String, style: String = "", isStandard: Boolean = false): String {
        // Nobody can guess it, so nothing in the mail runs, whatever slipped through.
        val key = ByteArray(16).also(random::nextBytes).joinToString("") { "%02x".format(it) }
        val policy = "default-src 'none'; script-src 'nonce-$key'; style-src 'unsafe-inline'; img-src data: $PICTURES; form-action 'none'; base-uri 'none'"
        return buildString(html.length + SCRIPT.length + STYLE.length + 2000) {
            append(if (isStandard) "<!DOCTYPE html>" else OLDER_KIND).append("<html data-setup=\"").append(escaped(CoreJson.encodeToString(serializer(), this@MailPage)))
            append("\"><head><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"").append(policy)
            // The title is what a screen reader calls the page.
            append("\"><meta name=\"referrer\" content=\"no-referrer\"><title>").append(escaped(text(R.string.word_message))).append("</title><style>").append(STYLE)
            if (heading.isNotEmpty()) append("\n@page{margin:14mm}")
            // Before the mail, so that nothing in it can swallow it.
            append("</style><script nonce=\"").append(key).append("\">").append(SCRIPT).append("</script></head><body style=\"").append(escaped(style)).append("\">")
            if (heading.isNotEmpty()) append("<header>").append(heading).append("</header>")
            // At first hidden, from screen readers only: see SCRIPT. On paper there are none.
            append("<div id=\"mail\"").append(if (heading.isEmpty()) " aria-hidden=\"true\">" else ">").append(html).append("</div></body></html>")
        }
    }

    companion object {
        /** Where every picture on the page seems to be; [MailPictures] answers for it. No such place can exist. */
        const val PICTURES = "https://waft-picture.invalid/"
        const val ATTACHED = "attached"

        /** The kind of page older mail is written for: only in one like this, the pieces of a picture in the cells of a table stand close together. */
        private const val OLDER_KIND = """<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN" "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd">"""

        private val random = SecureRandom()

        private val STYLE by lazy {
            // The page is as tall as its view and never moves in it. The size of the text is up to that view.
            asset("mail-page.css").replace(COMMENT, "") + "\nhtml{overflow:hidden}.waft-more{font-size:17px}" +
                ".waft-mark{position:absolute;opacity:.45;border-radius:2px;pointer-events:none;background:#ffcf33}.waft-mark.waft-current{background:#ff8a00}"
        }

        /**
         * The parts of one script. What they call an iPhone's web view by leads to [MailWebView].
         *
         * A web view before version 150 may take what a page came with for empty, and then a screen reader finds no
         * word of it. It looks again when something changes: so the mail comes a moment after its page.
         */
        private val SCRIPT by lazy {
            listOf("mail-old", "mail-page", "mail-style", "mail-fit", "mail-dark", "mail-blocks", "mail-translate", "mail-find").joinToString(
                "\n",
                "document.addEventListener(\"DOMContentLoaded\", () => {\n\"use strict\";\n" +
                    "const webkit = { messageHandlers: { waft: { postMessage: (message) => waftApp.hear(JSON.stringify(message)) } } };\n",
                "\nconst tell = () => setTimeout(() => mail.removeAttribute(\"aria-hidden\"), 400);\n" +
                    "requestAnimationFrame(() => requestAnimationFrame(tell));\nstart();\n});",
            ) { asset("$it.js") }.replace("waft-picture://", PICTURES).replace(ASSIGNMENT, "$1 = $1 $2 ").replace(LIST) { it.value.replace(", ", "):not(") }
        }

        /** `a ||= b`, which web views only know since version 85. */
        private val ASSIGNMENT = Regex("""([\w.]+) (\|\||\?\?)= """)

        /** `:not(a, b)`, since version 88. */
        private val LIST = Regex(""":not\([\w, ]+\)""")
        private val COMMENT = Regex("""/\*.*?\*/""", RegexOption.DOT_MATCHES_ALL)

        private fun asset(name: String) = app.context.assets.open("mail/$name").use { it.readBytes().decodeToString() }

        /** Reads the scripts ahead of the first mail. */
        fun prepare() = check(STYLE.isNotEmpty() && SCRIPT.isNotEmpty())

        fun escaped(text: String): String {
            if (text.none { it == '&' || it == '<' || it == '>' || it == '"' }) return text
            return buildString(text.length + 32) {
                for (letter in text) when (letter) {
                    '&' -> append("&amp;")
                    '<' -> append("&lt;")
                    '>' -> append("&gt;")
                    '"' -> append("&quot;")
                    else -> append(letter)
                }
            }
        }
    }
}
