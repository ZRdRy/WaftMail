package app.waftmail.features.compose.editor

import androidx.compose.ui.graphics.Color
import app.waftmail.features.compose.text.HtmlText

/** A colour written in HTML. */
data class CssColor(val red: Float, val green: Float, val blue: Float, val opacity: Float = 1f) {
    /**
     * The colour as it can be read on the page. Black text is written for white paper: on dark paper it takes
     * the colour of the text, which is `null` here, and dark colours get lighter.
     */
    fun readable(isDark: Boolean): Color? {
        val high = maxOf(red, green, blue)
        val low = minOf(red, green, blue)
        if (high - low < 0.12f) return if (high < 0.35f || isDark && high < 0.6f || !isDark && high > 0.85f) null else color
        val brightness = 0.3f * red + 0.59f * green + 0.11f * blue
        return when {
            isDark && brightness < 0.5f -> mixed(1f, (0.5f - brightness) / (1 - brightness))
            !isDark && brightness > 0.8f -> mixed(0f, (brightness - 0.6f) / brightness)
            else -> color
        }
    }

    private val color get() = Color(red, green, blue, opacity.coerceIn(0.5f, 1f))

    private fun mixed(other: Float, part: Float): Color {
        fun mix(value: Float) = value + (other - value) * part
        return Color(mix(red), mix(green), mix(blue))
    }

    companion object {
        fun of(written: String): CssColor? {
            val text = HtmlText.trimmed(written).lowercase()
            if (text.startsWith("#")) {
                var digits = text.drop(1)
                if (digits.length == 3 || digits.length == 4) digits = digits.map { "$it$it" }.joinToString("")
                return if (digits.length == 6 || digits.length == 8) digits.take(6).toIntOrNull(16)?.let(::of) else null
            }
            if (text.startsWith("rgb") && '(' in text && ')' in text) {
                val parts = text.substringAfter('(').substringBeforeLast(')').split(' ', ',', '/').filter { it.isNotEmpty() }
                    .map { if (it.endsWith("%")) (it.dropLast(1).toFloatOrNull() ?: 0f) / 100 * 255 else it.toFloatOrNull() ?: 0f }
                if (parts.size < 3) return null
                fun part(at: Int) = (parts[at] / 255).coerceIn(0f, 1f)
                return CssColor(part(0), part(1), part(2), parts.getOrElse(3) { 1f })
            }
            return names[text]?.let(::of)
        }

        private fun of(value: Int) = CssColor((value shr 16 and 255) / 255f, (value shr 8 and 255) / 255f, (value and 255) / 255f)

        private val names = mapOf(
            "black" to 0x000000, "white" to 0xffffff, "gray" to 0x808080, "grey" to 0x808080, "silver" to 0xc0c0c0, "red" to 0xff0000, "maroon" to 0x800000,
            "orange" to 0xffa500, "yellow" to 0xffff00, "olive" to 0x808000, "green" to 0x008000, "lime" to 0x00ff00, "teal" to 0x008080, "aqua" to 0x00ffff,
            "cyan" to 0x00ffff, "blue" to 0x0000ff, "navy" to 0x000080, "purple" to 0x800080, "fuchsia" to 0xff00ff, "magenta" to 0xff00ff, "pink" to 0xffc0cb,
            "brown" to 0xa52a2a, "darkgray" to 0xa9a9a9, "darkgrey" to 0xa9a9a9, "dimgray" to 0x696969, "darkblue" to 0x00008b, "darkred" to 0x8b0000,
            "darkgreen" to 0x006400, "crimson" to 0xdc143c, "tomato" to 0xff6347, "gold" to 0xffd700, "indigo" to 0x4b0082, "violet" to 0xee82ee,
        )
    }
}
