package app.waftmail.features.compose.editor

import android.text.TextPaint
import androidx.compose.ui.graphics.toArgb
import app.waftmail.features.compose.text.LineStyle
import app.waftmail.features.compose.text.LineStyle.Kind
import app.waftmail.features.compose.text.ListNumbers
import app.waftmail.features.compose.text.ListNumbers.Marker
import app.waftmail.features.compose.text.RichBox
import app.waftmail.ui.Palette
import kotlin.math.roundToInt

/** The sizes and colours of the text being written, in pixels. */
data class EditorStyle(
    val palette: Palette, val density: Float,
    /** Grows with the reader's text size. */
    val scale: Float,
    /** For a text that is only quoted. */
    val isQuiet: Boolean = false,
) {
    /** The letters of a line, in the middle of rows that are all of one height. */
    data class Letters(val size: Float, val height: Float, val isBold: Boolean, val isMono: Boolean, val ascent: Int, val descent: Int)

    private fun letters(size: Int, row: Int, isBold: Boolean = false, isMono: Boolean = false): Letters {
        val own = TextPaint().apply { textSize = scaled(size.toFloat()) }.fontMetrics
        val height = own.descent - own.ascent
        val whole = scaled(row.toFloat()).roundToInt()
        val ascent = (own.ascent - (whole - height) / 2).roundToInt()
        return Letters(scaled(size.toFloat()), height, isBold, isMono, ascent, whole + ascent)
    }

    val body = letters(17, 27)
    private val headings = listOf(letters(25, 33, isBold = true), letters(21, 29, isBold = true), letters(18, 27, isBold = true))
    private val code = letters(14, 21, isMono = true)

    val ink = palette.ink.toArgb()
    val quiet = palette.ink2.toArgb()
    val link = palette.brandText.toArgb()
    val brand = palette.brand.toArgb()
    val wash = palette.wash.toArgb()
    val hairline = palette.hairline.toArgb()

    fun px(dp: Float): Int = (dp * density).roundToInt()
    fun scaled(dp: Float): Float = dp * density * scale

    /** What lines look like that stand below one another. */
    fun looks(lines: List<LineStyle>): List<LineLook> {
        val numbers = ListNumbers()
        return lines.mapIndexed { at, line -> look(line, lines.getOrNull(at - 1), lines.getOrNull(at + 1), numbers.marker(line)) }
    }

    private fun look(line: LineStyle, previous: LineStyle?, next: LineStyle?, marker: Marker?): LineLook {
        var indent = 0
        val bars = ArrayList<LineLook.Bar>(line.boxes.size)
        var ground: LineLook.Bar? = null
        for (box in line.boxes) {
            fun runs(other: LineStyle?) = other != null && other.boxes.any { it.id == box.id }
            when (box.kind) {
                RichBox.Kind.Quote -> {
                    bars += LineLook.Bar(indent, !runs(previous), !runs(next))
                    indent += px(15f)
                }
                RichBox.Kind.Code -> {
                    ground = LineLook.Bar(indent, !runs(previous), !runs(next))
                    indent += px(12f)
                }
                RichBox.Kind.Bullets, is RichBox.Kind.Numbers -> indent += scaled(24f).roundToInt()
                RichBox.Kind.Item, RichBox.Kind.Plain -> {}
            }
        }
        val letters = when (val kind = line.kind) {
            is Kind.Heading -> headings[(kind.level - 1).coerceIn(0, 2)]
            else -> if (line.isCode) code else body
        }
        val follows = previous != null && previous.isParagraph && line.isParagraph && previous.boxes == line.boxes
        return LineLook(
            letters, line.kind.isText, if (line.isQuote || isQuiet) quiet else ink, indent, if (follows) px(12f) else 0, edge(line, previous), edge(line, next),
            bars, ground, marker,
        )
    }

    /** The room a quote or a code block keeps at its first and last line. */
    private fun edge(line: LineStyle, other: LineStyle?): Int {
        val ending = line.boxes.filter { box -> other == null || other.boxes.none { it.id == box.id } }
        return when {
            ending.any { it.kind == RichBox.Kind.Code } -> px(16f)
            ending.any { it.kind == RichBox.Kind.Quote } -> px(6f)
            else -> 0
        }
    }
}

/** How one line of the text is set. */
data class LineLook(
    val letters: EditorStyle.Letters,
    /** Or else it is one object, which says itself how high it is. */
    val isText: Boolean, val color: Int, val indent: Int,
    /** The distance from the paragraph above. */
    val gap: Int,
    /** What a quote or a code block leaves free above and below. */
    val top: Int, val bottom: Int,
    /** Beside a quote. */
    val bars: List<Bar>,
    /** Under code. */
    val ground: Bar?,
    /** In front of a list entry. */
    val marker: Marker?,
) {
    /** It runs through all lines of its box. */
    data class Bar(val left: Int, val isFirst: Boolean, val isLast: Boolean)
}
