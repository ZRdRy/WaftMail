package app.waftmail.features.compose.editor

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.drawable.Drawable
import android.text.TextPaint
import android.text.TextUtils
import android.text.style.ReplacementSpan
import android.util.Base64
import androidx.annotation.DrawableRes
import app.waftmail.R
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.features.compose.text.HtmlTree
import app.waftmail.features.compose.text.LineStyle
import app.waftmail.ui.text
import kotlin.math.ceil
import kotlin.math.roundToInt

/**
 * Something in the text that is not text: a picture, a line across the page, or HTML that cannot be edited
 * here. [room]: how wide it may be.
 */
class ObjectSpan(context: Context, val html: String, kind: LineStyle.Kind, val room: Int, private val style: EditorStyle) : ReplacementSpan() {
    private val drawn: Drawn = when (kind) {
        LineStyle.Kind.Rule -> Rule()
        LineStyle.Kind.Island -> {
            val words = HtmlText.readable(html).split(' ', '\n', '\t').filter { it.isNotEmpty() }.take(20).joinToString(" ")
            card(context, words.ifEmpty { text(R.string.original_layout) }, R.drawable.ic_table, isLine = true)
        }
        else -> {
            val tag = HtmlTree(html).top.firstOrNull()
            val bytes = tag?.attribute("src")?.let(::bytes)
            bytes?.let { picture(it, tag.attribute("width")) } ?: card(context, tag?.attribute("alt").orEmpty().ifEmpty { text(R.string.image) }, R.drawable.ic_image, isLine = false)
        }
    }

    override fun getSize(paint: Paint, text: CharSequence, start: Int, end: Int, fm: Paint.FontMetricsInt?): Int {
        if (fm != null) {
            fm.ascent = drawn.below - drawn.height
            fm.descent = drawn.below
            fm.top = fm.ascent
            fm.bottom = fm.descent
        }
        return drawn.width
    }

    override fun draw(canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float, top: Int, y: Int, bottom: Int, paint: Paint) =
        drawn.draw(canvas, x.roundToInt(), y + drawn.below - drawn.height)

    private abstract class Drawn(val width: Int, val height: Int, /** The letters' baseline. */ val below: Int) {
        abstract fun draw(canvas: Canvas, left: Int, top: Int)
    }

    private inner class Rule : Drawn(room, style.px(29f), style.px(7f)) {
        private val paint = Paint().also { it.color = style.hairline }

        override fun draw(canvas: Canvas, left: Int, top: Int) {
            val middle = (top + height / 2).toFloat()
            canvas.drawRect(left.toFloat(), middle, (left + width).toFloat(), middle + style.density, paint)
        }
    }

    private inner class Picture(private val bitmap: Bitmap, width: Int, height: Int) : Drawn(width, height, 0) {
        private val paint = Paint(Paint.FILTER_BITMAP_FLAG)

        override fun draw(canvas: Canvas, left: Int, top: Int) = canvas.drawBitmap(bitmap, null, Rect(left, top, left + width, top + height), paint)
    }

    private fun card(context: Context, words: String, @DrawableRes icon: Int, isLine: Boolean): Card {
        val paint = TextPaint(Paint.ANTI_ALIAS_FLAG).also { it.textSize = style.scaled(14f) }
        val width = if (isLine) room else minOf(room, (ceil(paint.measureText(words)) + style.scaled(12f + 17 + 7 + 12)).toInt())
        return Card(words, context.getDrawable(icon)?.mutate()?.also { it.setTint(style.quiet) }, isLine, paint, width)
    }

    /** Stands for what cannot be shown: a line of its own, or a small pill among the words. */
    private inner class Card(private val words: String, private val icon: Drawable?, private val isLine: Boolean, private val paint: TextPaint, width: Int) :
        Drawn(width, style.scaled(if (isLine) 46f else 30f).toInt(), if (isLine) 0 else style.scaled(9f).toInt()) {
        override fun draw(canvas: Canvas, left: Int, top: Int) {
            val radius = if (isLine) style.px(12f).toFloat() else height / 2f
            paint.color = style.wash
            canvas.drawRoundRect(left.toFloat(), top.toFloat(), (left + width).toFloat(), (top + height).toFloat(), radius, radius, paint)
            val side = style.scaled(17f).toInt()
            val margin = style.scaled(12f).toInt()
            val high = top + (height - side) / 2
            icon?.setBounds(left + margin, high, left + margin + side, high + side)
            icon?.draw(canvas)
            paint.color = style.quiet
            val start = margin + side + style.scaled(7f).toInt()
            val shown = TextUtils.ellipsize(words, paint, (width - start - margin).toFloat(), TextUtils.TruncateAt.END)
            canvas.drawText(shown, 0, shown.length, (left + start).toFloat(), top + (height - paint.ascent() - paint.descent()) / 2, paint)
        }
    }

    /** A picture that is part of the mail itself. Those on the web are not fetched. */
    private fun bytes(source: String): ByteArray? {
        val comma = source.indexOf(',')
        val head = source.take(maxOf(0, comma)).lowercase()
        if (!head.startsWith("data:image/") || !head.endsWith(";base64")) return null
        return runCatching { Base64.decode(source.substring(comma + 1), Base64.DEFAULT) }.getOrNull()
    }

    private fun picture(bytes: ByteArray, written: String?): Drawn? {
        val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
        if (options.outWidth <= 0 || options.outHeight <= 0) return null
        val shown = minOf(room, style.px(written?.removeSuffix("px")?.toFloatOrNull() ?: options.outWidth.toFloat())).coerceAtLeast(1)
        options.inJustDecodeBounds = false
        options.inSampleSize = maxOf(1, Integer.highestOneBit(options.outWidth / shown))
        val height = (options.outHeight.toFloat() * shown / options.outWidth).roundToInt().coerceAtLeast(1)
        return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)?.let { Picture(it, shown, height) }
    }
}
