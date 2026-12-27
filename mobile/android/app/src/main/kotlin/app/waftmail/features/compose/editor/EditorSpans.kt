package app.waftmail.features.compose.editor

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.Layout
import android.text.Spanned
import android.text.TextPaint
import android.text.style.LeadingMarginSpan
import android.text.style.LineBackgroundSpan
import android.text.style.LineHeightSpan
import android.text.style.MetricAffectingSpan
import androidx.compose.ui.graphics.toArgb
import androidx.core.graphics.withClip
import app.waftmail.features.compose.text.ListNumbers.Marker
import app.waftmail.features.compose.text.Look
import app.waftmail.features.compose.text.RichMark
import app.waftmail.features.compose.text.color
import app.waftmail.features.compose.text.link
import app.waftmail.features.compose.text.looks

/** Sets one line: its letters, how high its rows are, and what stands in front of it. */
open class LineSpan(val look: LineLook, protected val style: EditorStyle) : MetricAffectingSpan(), LineHeightSpan, LeadingMarginSpan {
    override fun updateMeasureState(paint: TextPaint) {
        paint.textSize = look.letters.size
        if (look.letters.isMono) paint.typeface = Typeface.MONOSPACE
        paint.set(look.letters.isBold, isItalic = false)
    }

    override fun updateDrawState(paint: TextPaint) {
        updateMeasureState(paint)
        paint.color = look.color
    }

    override fun chooseHeight(text: CharSequence, start: Int, end: Int, spanTop: Int, lineTop: Int, fm: Paint.FontMetricsInt) {
        text as Spanned
        val letters = look.letters
        // A row grows with a picture in it, but not with letters of another script.
        val isHigh = look.isText && fm.descent - fm.ascent > letters.descent - letters.ascent && text.getSpans(start, end, ObjectSpan::class.java).isNotEmpty()
        if (isHigh) {
            fm.ascent = minOf(fm.ascent, letters.ascent)
            fm.descent = maxOf(fm.descent, letters.descent)
        } else if (look.isText) {
            fm.ascent = letters.ascent
            fm.descent = letters.descent
        }
        if (start == text.getSpanStart(this)) fm.ascent -= look.gap + look.top
        if (end >= text.getSpanEnd(this)) fm.descent += look.bottom
        fm.top = fm.ascent
        fm.bottom = fm.descent
    }

    override fun getLeadingMargin(first: Boolean): Int = look.indent

    override fun drawLeadingMargin(
        canvas: Canvas, own: Paint, x: Int, dir: Int, top: Int, baseline: Int, bottom: Int, text: CharSequence, start: Int, end: Int, first: Boolean, layout: Layout,
    ) {
        if (look.bars.isEmpty() && look.marker == null) return
        text as Spanned
        val isFirst = start == text.getSpanStart(this)
        val isLast = layout.getLineEnd(layout.getLineForOffset(start)) >= text.getSpanEnd(this)
        paint.color = style.hairline
        for (bar in look.bars) {
            val from = if (isFirst && bar.isFirst) top + look.gap + look.top else top
            val to = if (isLast && bar.isLast) bottom - look.bottom else bottom
            val side = x + dir * bar.left
            val other = side + dir * style.px(3f)
            canvas.drawRect(minOf(side, other).toFloat(), from.toFloat(), maxOf(side, other).toFloat(), to.toFloat(), paint)
        }
        if (isFirst) look.marker?.let { draw(it, canvas, x, dir, baseline) }
    }

    private fun draw(marker: Marker, canvas: Canvas, x: Int, dir: Int, baseline: Int) {
        paint.color = style.ink
        when (marker) {
            is Marker.Number -> {
                paint.textSize = style.body.size
                paint.textAlign = if (dir > 0) Paint.Align.RIGHT else Paint.Align.LEFT
                canvas.drawText(marker.text, x + dir * (look.indent - style.scaled(6f)), baseline.toFloat(), paint)
            }
            is Marker.Bullet -> {
                val radius = style.scaled(2.75f)
                val middle = x + dir * (look.indent - style.scaled(14f) + radius)
                val height = baseline + (look.letters.ascent + look.letters.descent) / 2f
                when (marker.depth) {
                    0, 1 -> canvas.drawCircle(middle, height, radius, paint)
                    2 -> {
                        paint.style = Paint.Style.STROKE
                        paint.strokeWidth = style.density
                        canvas.drawCircle(middle, height, radius - style.density / 2, paint)
                        paint.style = Paint.Style.FILL
                    }
                    else -> canvas.drawRect(middle - radius, height - radius, middle + radius, height + radius, paint)
                }
            }
        }
    }

    companion object {
        /** What the text is drawn with belongs to the text. */
        @JvmStatic protected val paint = Paint(Paint.ANTI_ALIAS_FLAG)

        fun of(look: LineLook, style: EditorStyle): LineSpan = if (look.ground == null) LineSpan(look, style) else CodeSpan(look, look.ground, style)
    }
}

/** A line of code, on a ground of its own. */
private class CodeSpan(look: LineLook, private val ground: LineLook.Bar, style: EditorStyle) : LineSpan(look, style), LineBackgroundSpan {
    override fun drawBackground(
        canvas: Canvas, own: Paint, left: Int, right: Int, top: Int, baseline: Int, bottom: Int, text: CharSequence, start: Int, end: Int, row: Int,
    ) {
        text as Spanned
        val radius = style.px(12f)
        val inset = style.px(6f)
        val isFirst = ground.isFirst && start == text.getSpanStart(this)
        val isLast = ground.isLast && end >= text.getSpanEnd(this)
        val from = if (isFirst) top + look.gap + inset else top
        val to = if (isLast) bottom - inset else bottom
        paint.color = style.wash
        // Each row draws its part. Where the ground goes on, the round corners are out of sight.
        canvas.withClip(left + ground.left, from, right, to) {
            drawRoundRect(
                (left + ground.left).toFloat(), (if (isFirst) from else from - radius).toFloat(), right.toFloat(), (if (isLast) to else to + radius).toFloat(),
                radius.toFloat(), radius.toFloat(), paint,
            )
        }
    }
}

/** What the marks around a few words make of them. */
class MarksSpan(val marks: List<RichMark>, private val style: EditorStyle) : MetricAffectingSpan() {
    private val looks = marks.looks
    private val isLink = marks.link != null
    private val color = if (isLink) style.link else marks.color?.let(CssColor::of)?.readable(style.palette.isDark)?.toArgb()

    override fun updateMeasureState(paint: TextPaint) {
        if (Look.Code in looks) {
            paint.typeface = Typeface.MONOSPACE
            paint.textSize *= 0.9f
        }
        paint.set(Look.Bold in looks, Look.Italic in looks)
    }

    override fun updateDrawState(paint: TextPaint) {
        updateMeasureState(paint)
        if (color != null) paint.color = color
        if (isLink || Look.Underline in looks) paint.isUnderlineText = true
        if (Look.Strike in looks) paint.isStrikeThruText = true
        if (Look.Code in looks) paint.bgColor = style.wash
    }
}

/** Chinese letters have neither a slanted nor always a bold font: the system makes one of the usual one. */
private fun TextPaint.set(isBold: Boolean, isItalic: Boolean) {
    if (!isBold && !isItalic) return
    val now = typeface ?: Typeface.DEFAULT
    typeface = Typeface.create(now, maxOf(1, if (isBold && now.weight < 600) now.weight + 300 else now.weight), isItalic || now.isItalic)
}
