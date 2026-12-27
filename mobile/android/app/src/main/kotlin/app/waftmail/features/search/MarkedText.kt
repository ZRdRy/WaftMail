package app.waftmail.features.search

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.ui.LocalInk
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import java.text.Normalizer
import kotlin.math.abs

/** Between two words, the wide space of a Chinese keyboard included. */
private val Spaces = Regex("""[\s\p{Z}]+""")

/** The words of a search. */
fun String.words(): List<String> = split(Spaces).filter(String::isNotEmpty)

/** Text with the parts that match a search. */
@Immutable
data class MarkedString(val runs: List<Run>) {
    data class Run(val text: String, val isMarked: Boolean = false)

    val text = runs.joinToString("") { it.text }

    companion object {
        /** Marks every place in [text] where one of [words] stands. */
        fun of(text: String, words: List<String>): MarkedString {
            val plain = Plain(text)
            val isMarked = BooleanArray(text.length)
            for (word in words.map { it.plain() }) {
                var at = if (word.isEmpty()) -1 else plain.text.indexOf(word)
                while (at >= 0) {
                    val end = at + word.length
                    isMarked.fill(true, plain.start(at), plain.end(end))
                    at = plain.text.indexOf(word, end)
                }
            }
            val runs = ArrayList<Run>()
            var from = 0
            for (at in 1..text.length) {
                if (at < text.length && isMarked[at] == isMarked[from]) continue
                runs += Run(text.substring(from, at), isMarked[from])
                from = at
            }
            return MarkedString(runs)
        }

        /**
         * A snippet as the mail code writes it: each match stands between the characters 1 and 2. It becomes
         * one line, cut at its start so that the first match is near the front.
         */
        fun ofSnippet(snippet: String): MarkedString {
            val pieces = snippet.replace(Spaces, " ").trim().split('\u0001', '\u0002')
            val runs = pieces.mapIndexedNotNull { at, piece -> if (piece.isEmpty()) null else Run(piece, isMarked = at % 2 == 1) }
            return MarkedString(cutStart(runs))
        }

        /** A row shows one line: a match far into the text would not be seen. */
        private fun cutStart(runs: List<Run>): List<Run> {
            val front = runs.firstOrNull()?.text.orEmpty()
            if (runs.size < 2 || runs[0].isMarked || front.sumOf(::width) <= 28) return runs
            var room = 20
            val tail = front.takeLastWhile { room -= width(it); room >= 0 }
            // Not from the middle of a word.
            val whole = tail.dropWhile { it in 'a'..'z' || it in 'A'..'Z' }.dropWhile { it == ' ' }
            return listOf(Run("…" + whole.ifEmpty { tail })) + runs.drop(1)
        }

        /** A Chinese character is as wide as two letters. The first half of a picture does not count, so that it stays whole. */
        private fun width(char: Char) = when {
            char.isHighSurrogate() -> 0
            char < '\u0800' -> 1
            else -> 2
        }
    }
}

/** A text the way a search sees it, which overlooks case, accents and the width of letters. */
fun String.plain(): String = Plain(this).text

/** The same, and where in [source] each of its letters came from. */
private class Plain(private val source: String) {
    private val places = ArrayList<Int>(source.length)
    val text = buildString(source.length) {
        var at = 0
        while (at < source.length) {
            val code = source.codePointAt(at)
            for (letter in plain(code)) {
                append(letter)
                places += at
            }
            at += Character.charCount(code)
        }
    }

    fun start(at: Int) = places[at]

    /** An accent belongs to the letter before it. */
    fun end(at: Int): Int {
        var next = at
        while (next < places.size && places[next] == places[at - 1]) next += 1
        return places.getOrNull(next) ?: source.length
    }

    private fun plain(code: Int): String = when (code) {
        in 0..0x7f -> code.toChar().lowercase()
        // Chinese characters and Korean syllables are whole as they are.
        in 0x3400..0xd7a3 -> code.toChar().toString()
        else -> Normalizer.normalize(String(Character.toChars(code)), Normalizer.Form.NFKD).filter { it.category != CharCategory.NON_SPACING_MARK }.lowercase()
    }
}

/** Shows a [MarkedString] on one line, with its matches on a soft yellow. */
@Composable
fun MarkedText(
    string: MarkedString, modifier: Modifier = Modifier, size: TextUnit = 17.sp, weight: FontWeight = FontWeight.Normal, color: Color = LocalInk.current,
    overflow: TextOverflow = TextOverflow.Ellipsis,
) {
    if (string.runs.none { it.isMarked }) return Text(string.text, modifier, size, weight, color, lines = 1, overflow = overflow)
    val fill = colors.pick(0xffffe28a, 0x47facc3c)
    val ink = colors.pick(0xff1c1400, 0xffffe28a)
    val text = remember(string, ink) {
        buildAnnotatedString { for (run in string.runs) if (run.isMarked) withStyle(SpanStyle(ink)) { append(run.text) } else append(run.text) }
    }
    // Written by the layout and read by the drawing right after it.
    val layout = remember { mutableStateOf<TextLayoutResult?>(null) }
    Text(
        text, modifier.drawBehind { layout.value?.let { mark(it, text.spanStyles, fill) } }, size, weight, color, lines = 1, overflow = overflow,
        onLayout = { layout.value = it },
    )
}

@Composable
fun MarkedText(
    text: String, words: List<String>, modifier: Modifier = Modifier, size: TextUnit = 17.sp, weight: FontWeight = FontWeight.Normal, color: Color = LocalInk.current,
    overflow: TextOverflow = TextOverflow.Ellipsis,
) = MarkedText(remember(text, words) { MarkedString.of(text, words) }, modifier, size, weight, color, overflow)

private fun DrawScope.mark(layout: TextLayoutResult, marks: List<AnnotatedString.Range<SpanStyle>>, fill: Color) {
    val inset = 1.dp.toPx()
    val height = layout.getLineBottom(0) - layout.getLineTop(0) - 2 * inset
    for (mark in marks) {
        // What was cut off has no width.
        val from = layout.getHorizontalPosition(mark.start, true)
        val to = layout.getHorizontalPosition(mark.end, true)
        if (from != to) drawRoundRect(fill, Offset(minOf(from, to), inset), Size(abs(to - from), height), CornerRadius(3.dp.toPx()))
    }
}
