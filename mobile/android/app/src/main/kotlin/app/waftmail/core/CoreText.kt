package app.waftmail.core

import android.content.Context
import app.waftmail.R

/**
 * The mail code writes its messages in Chinese. `messages/<language>.json` holds them in the other
 * languages under the same words, with `{0}` for a value (the desktop app's own translations).
 */
class CoreText(private val texts: Map<String, String>) {
    private class Pattern(
        val expression: Regex,
        /** `{0}`, `{1}`… in the order the message says them. */
        val values: List<String>,
        val text: String,
    )

    /** The texts with values, the most specific first. */
    private val patterns: List<Pattern> = texts.mapNotNull { (key, text) ->
        val values = VALUE.findAll(key).toList()
        if (values.isEmpty() || key.startsWith("{")) return@mapNotNull null
        val source = buildString {
            append('^')
            var last = 0
            for (value in values) {
                append(Regex.escape(key.substring(last, value.range.first))).append("(.+?)")
                last = value.range.last + 1
            }
            append(Regex.escape(key.substring(last))).append('$')
        }
        Pattern(Regex(source, RegexOption.DOT_MATCHES_ALL), values.map { it.value }, text)
    }.sortedByDescending { it.expression.pattern.length }

    fun translate(message: String): String {
        if (texts.isEmpty() || message.none(::isHan)) return message
        texts[message]?.let { return it }
        // A text with values, "连接成功（模型：deepseek）": each value is a message of its own.
        for (pattern in patterns) {
            val match = pattern.expression.find(message) ?: continue
            return pattern.values.foldIndexed(pattern.text) { at, text, value -> text.replace(value, translate(match.groupValues[at + 1])) }
        }
        // A heading and a detail from elsewhere: "收信失败：connection reset".
        val colon = message.indexOfFirst { it == ':' || it == '：' }
        if (colon < 0) return message
        val heading = message.substring(0, colon)
        val detail = message.substring(colon + 1).trim()
        if (heading.none(::isHan)) return "$heading: ${translate(detail)}"
        return texts[heading]?.let { "$it · ${translate(detail)}" } ?: message
    }

    companion object {
        private val VALUE = Regex("""\{\d\}""")
        private var app: () -> CoreText = { CoreText(emptyMap()) }
        private var known: Pair<String, CoreText>? = null

        /** The language of the interface, as the mail code names it. */
        fun language(context: Context): String = context.getString(R.string.language)

        fun prepare(context: Context) {
            app = {
                val language = language(context)
                known?.takeIf { it.first == language }?.second ?: read(context, language).also { known = language to it }
            }
        }

        /** Nothing has to be translated in Simplified Chinese. */
        private fun read(context: Context, language: String): CoreText {
            if (language == "zh-CN") return CoreText(emptyMap())
            val file = runCatching { context.assets.open("messages/$language.json").use { it.readBytes().decodeToString() } }
            return CoreText(file.map { CoreJson.decodeFromString<Map<String, String>>(it) }.getOrDefault(emptyMap()))
        }

        fun localized(message: String): String = app().translate(message)

        /** Whether the mail code's words are shown in another language than its own. */
        val isTranslating: Boolean get() = app().texts.isNotEmpty()

        private fun isHan(char: Char) = char in '\u3400'..'\u9FFF'
    }
}
