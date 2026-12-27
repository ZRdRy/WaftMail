package app.waftmail.features.compose.editor

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.drawable.Drawable
import android.os.SystemClock
import android.text.Layout
import android.text.Spannable
import android.util.TypedValue
import android.view.Gravity
import android.widget.TextView
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import app.waftmail.features.compose.text.RichText
import app.waftmail.ui.colors
import kotlin.math.abs

/** The text of a message, to write in. [set] tells the view what the page around it knows. */
@Composable
fun EditorView(editor: Editor, modifier: Modifier = Modifier, set: (EditorField) -> Unit) {
    val style = editorStyle()
    AndroidView({ EditorField(it, editor) }, modifier.fillMaxWidth(), onRelease = EditorField::leave) { field ->
        field.set(style)
        set(field)
    }
}

/** A text that is only read, looking as in the editor. [zoom]: how large next to that. */
@Composable
fun RichTextView(text: RichText, modifier: Modifier = Modifier, zoom: Float = 1f, isQuiet: Boolean = false, isWriting: Boolean = false) {
    val style = editorStyle(zoom, isQuiet)
    AndroidView({ RichTextView(it) }, modifier.fillMaxWidth()) { it.show(text, style, isWriting) }
}

@Composable
private fun editorStyle(zoom: Float = 1f, isQuiet: Boolean = false): EditorStyle {
    val palette = colors
    val density = LocalDensity.current
    return remember(palette, density, zoom, isQuiet) { EditorStyle(palette, density.density, with(density) { 17.sp.toPx() / 17.dp.toPx() } * zoom, isQuiet) }
}

@SuppressLint("AppCompatCustomView")
private class RichTextView(context: Context) : TextView(context) {
    private val dress = EditorDress(context)
    private val dot = WritingDot()
    private var said: RichText? = null
    private var style: EditorStyle? = null
    private var isWriting = false

    init {
        setTextIsSelectable(true)
        includeFontPadding = false
        gravity = Gravity.TOP or Gravity.START
    }

    fun show(text: RichText, style: EditorStyle, isWriting: Boolean) {
        this.isWriting = isWriting
        if (style != this.style) look(style)
        if (text !== said) setText(text.letters, BufferType.SPANNABLE)
        said = text
        this.style = style
        dress()
        invalidate()
    }

    private fun dress() {
        dress.dress(text as? Spannable ?: return, said ?: return, style ?: return, width)
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        super.onSizeChanged(width, height, oldWidth, oldHeight)
        if (width != oldWidth) post(::dress)
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val style = style ?: return
        if (!isWriting) return
        dot.draw(canvas, layout, length() - 1, dress.look((said?.lines?.size ?: 0).coerceAtLeast(1) - 1).letters, style)
        if (ValueAnimator.areAnimatorsEnabled()) postInvalidateOnAnimation()
    }
}

internal fun TextView.look(style: EditorStyle) {
    setTextSize(TypedValue.COMPLEX_UNIT_PX, style.body.size)
    setTextColor(style.ink)
    highlightColor = style.brand and 0xffffff or 0x47000000
    fun tinted(handle: Drawable?) = handle?.mutate()?.also { it.setTint(style.brand) }
    tinted(textSelectHandle)?.let(::setTextSelectHandle)
    tinted(textSelectHandleLeft)?.let(::setTextSelectHandleLeft)
    tinted(textSelectHandleRight)?.let(::setTextSelectHandleRight)
}

/** The middle of the letters in the row of a place. */
internal fun Layout.middle(offset: Int, letters: EditorStyle.Letters): Float = getLineBaseline(getLineForOffset(offset)) + (letters.ascent + letters.descent) / 2f

/** Where the AI is writing. */
internal class WritingDot {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private var last = Rect()

    /** Returns its place, if that is a new one. */
    fun draw(canvas: Canvas, layout: Layout?, end: Int, letters: EditorStyle.Letters, style: EditorStyle): Rect? {
        if (layout == null) return null
        val radius = style.px(4f)
        val x = minOf(layout.getPrimaryHorizontal(end) + 2 * radius, (layout.width - radius).toFloat())
        val y = layout.middle(end, letters)
        val beat = if (ValueAnimator.areAnimatorsEnabled()) abs(SystemClock.uptimeMillis() % 800 - 400) / 400f else 1f
        paint.color = style.brand
        paint.alpha = (255 * (0.35f + 0.65f * beat)).toInt()
        canvas.drawCircle(x, y, radius.toFloat(), paint)
        val place = Rect((x - radius).toInt(), (y - radius).toInt(), (x + radius).toInt(), (y + radius).toInt())
        return if (place == last) null else place.also { last = it }
    }
}
