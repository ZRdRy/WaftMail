package app.waftmail.mail

import android.content.ClipData
import android.content.ClipDescription
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Point
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.text.TextPaint
import android.text.TextUtils
import android.view.View
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalView
import app.waftmail.core.AttachmentInfo
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.Palette
import app.waftmail.ui.colors
import app.waftmail.ui.fileIcon
import app.waftmail.ui.menus
import app.waftmail.ui.takenWhenHeld

/**
 * Beside other pages or other apps, this file can be dragged out of its letter: into the message that is
 * being written, or over there. It is fetched when somebody reads what was dropped.
 */
@Composable
fun Modifier.dragsOut(attachment: AttachmentInfo): Modifier {
    val view = LocalView.current
    val palette = colors
    return takenWhenHeld(attachment.id, { app.router.isSideBySide || app.activity?.isInMultiWindowMode == true }) {
        menus.close()
        val clip = ClipData(ClipDescription(MailFiles.name(attachment), arrayOf(MailFiles.type(attachment))), ClipData.Item(MailFiles.address(attachment)))
        val card = FileCard(view.context, attachment, palette)
        // For our own page there is nothing to ask; another app gets leave to read this one file.
        view.startDragAndDrop(clip, card, attachment, View.DRAG_FLAG_GLOBAL or View.DRAG_FLAG_GLOBAL_URI_READ).also { if (it) Haptic.hold() }
    }
}

/** A file on its way, small enough not to hide where it goes: a photo as such, others with their name. */
private class FileCard(private val context: Context, private val attachment: AttachmentInfo, private val colors: Palette) : View.DragShadowBuilder() {
    private val unit = context.resources.displayMetrics.density
    private val photo: Bitmap? = if (attachment.isPhoto) PhotoStore.known(attachment.photo())?.asAndroidBitmap() else null
    private val words = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 14.5f * unit
        typeface = Typeface.create(Typeface.DEFAULT, 500, false)
        color = colors.ink.toArgb()
    }
    private val name = MailFiles.name(attachment)
    private val edge = 12 * unit
    private val width = if (photo != null) 132 * unit else minOf(260 * unit, words.measureText(name) + 68 * unit)
    private val height = (if (photo != null) 132 else 54) * unit

    override fun onProvideShadowMetrics(size: Point, touch: Point) {
        size.set((width + 2 * edge).toInt(), (height + 2 * edge).toInt())
        touch.set(size.x / 2, (size.y + 10 * unit).toInt().coerceAtMost(size.y - 1))
    }

    override fun onDrawShadow(canvas: Canvas) {
        canvas.translate(edge, edge)
        val card = RectF(0f, 0f, width, height)
        val corner = (if (photo != null) 16 else 14) * unit
        val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
        paint.color = colors.raised.toArgb()
        paint.setShadowLayer(8 * unit, 0f, 3 * unit, 0x40101a38)
        canvas.drawRoundRect(card, corner, corner, paint)
        paint.clearShadowLayer()
        if (photo != null) {
            canvas.clipPath(Path().apply { addRoundRect(card, corner, corner, Path.Direction.CW) })
            val side = minOf(photo.width, photo.height)
            val (x, y) = (photo.width - side) / 2 to (photo.height - side) / 2
            return canvas.drawBitmap(photo, Rect(x, y, x + side, y + side), card, paint)
        }
        paint.color = attachment.tint.toArgb()
        canvas.drawRoundRect(8 * unit, 8 * unit, 40 * unit, 46 * unit, 8 * unit, 8 * unit, paint)
        context.getDrawable(fileIcon(attachment.filename, attachment.mimeType))?.mutate()?.run {
            setTint(0xffffffff.toInt())
            setBounds((15 * unit).toInt(), (18 * unit).toInt(), (33 * unit).toInt(), (36 * unit).toInt())
            draw(canvas)
        }
        canvas.drawText(TextUtils.ellipsize(name, words, width - 64 * unit, TextUtils.TruncateAt.MIDDLE).toString(), 50 * unit, 32 * unit, words)
    }
}
