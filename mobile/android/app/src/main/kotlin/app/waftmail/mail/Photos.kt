package app.waftmail.mail

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.ConnectivityManager
import android.util.LruCache
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.core.AttachmentInfo
import app.waftmail.stores.app
import app.waftmail.ui.Icon
import app.waftmail.ui.colors
import java.io.File
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** A picture to look at: one that came with a mail, or one that is about to be sent. */
@Immutable
class Photo(
    val id: String, val name: String, val size: Long,
    /** What it came as. */
    val attachment: AttachmentInfo? = null,
    /** Its file, or none if there is something to ask first and nobody wants to see it yet. */
    val file: suspend (isWanted: Boolean) -> File?,
)

fun AttachmentInfo.photo() = Photo(id, MailFiles.name(this), size, this) { isWanted -> (MailFiles.fetch(id, isWanted) as? MailFiles.Fetched.Ready)?.file }

/** A picture the photo viewer can show. */
val AttachmentInfo.isPhoto: Boolean get() = isPhoto(filename, mimeType)

fun isPhoto(filename: String, mimeType: String): Boolean = when (mimeType.lowercase()) {
    "image/jpeg", "image/png", "image/heic", "image/heif", "image/webp", "image/gif", "image/avif" -> true
    "application/octet-stream", "" -> filename.substringAfterLast('.', "").lowercase() in setOf("jpg", "jpeg", "png", "heic", "webp", "gif", "avif")
    else -> false
}

/** Decodes photos no larger than they are shown. */
object PhotoStore {
    /** The longer side in pixels, so that a photo fills a square of the grid or the whole screen. */
    enum class Size(val side: Int) { Small(500), Medium(720), Large(1000), Full(2800) }

    private val kept = object : LruCache<String, Bitmap>(64 shl 20) {
        override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount
    }
    private val desk = Dispatchers.IO.limitedParallelism(3)

    /** [isWanted]: somebody opened it. Unasked, only what is small enough is fetched. */
    suspend fun picture(photo: Photo, size: Size, isWanted: Boolean = false): ImageBitmap? {
        kept[key(photo, size)]?.let { return it.asImageBitmap() }
        if (!isWanted && photo.size > limit()) return null
        val file = runCatching { photo.file(isWanted) }.getOrNull() ?: return null
        val picture = withContext(desk) { runCatching { read(file, size.side) }.getOrNull() } ?: return null
        kept.put(key(photo, size), picture)
        return picture.asImageBitmap()
    }

    /** The largest that is at hand. */
    fun known(photo: Photo): ImageBitmap? = Size.entries.asReversed().firstNotNullOfOrNull { kept[key(photo, it)] }?.asImageBitmap()

    /** For when memory runs short. */
    fun forget() = kept.evictAll()

    private fun key(photo: Photo, size: Size) = "${photo.id}/${size.side}"

    /** While the phone saves data, only little is fetched unasked. */
    private fun limit(): Long {
        val network = app.context.getSystemService(ConnectivityManager::class.java)
        return if (network.isActiveNetworkMetered && network.restrictBackgroundStatus == ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED) 1L shl 20 else 12L shl 20
    }

    private fun read(file: File, side: Int): Bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
        val share = side.toFloat() / maxOf(info.size.width, info.size.height)
        if (share < 1) decoder.setTargetSize((info.size.width * share).roundToInt().coerceAtLeast(1), (info.size.height * share).roundToInt().coerceAtLeast(1))
    }
}

/** Fills [frame] with a picture, whatever its shape; what does not fit is cut off at both sides. */
fun DrawScope.drawCovering(picture: ImageBitmap, frame: Rect, alpha: Float = 1f) {
    if (frame.width < 1f || frame.height < 1f) return
    val scale = maxOf(frame.width / picture.width, frame.height / picture.height)
    val part = IntSize((frame.width / scale).roundToInt().coerceIn(1, picture.width), (frame.height / scale).roundToInt().coerceIn(1, picture.height))
    drawImage(
        picture, IntOffset((picture.width - part.width) / 2, (picture.height - part.height) / 2), part,
        IntOffset(frame.left.roundToInt(), frame.top.roundToInt()), IntSize(frame.width.roundToInt(), frame.height.roundToInt()), alpha,
        filterQuality = FilterQuality.Medium,
    )
}

/** Where a picture of this shape stands when all of it is to be seen in [frame]. */
fun ImageBitmap.fitted(frame: Rect): Rect {
    val scale = minOf(frame.width / width, frame.height / height)
    val size = Size(width * scale, height * scale)
    return Rect(frame.center.x - size.width / 2, frame.center.y - size.height / 2, frame.center.x + size.width / 2, frame.center.y + size.height / 2)
}

/** One photo in its square, small enough to scroll past. */
@Composable
fun PhotoTile(photo: Photo, size: PhotoStore.Size, modifier: Modifier = Modifier) {
    var picture by remember(photo.id) { mutableStateOf(PhotoStore.known(photo)) }
    // It is fetched when it is opened.
    var isWaiting by remember(photo.id) { mutableStateOf(false) }
    val shown = remember(photo.id) { Animatable(if (picture == null) 0f else 1f) }
    LaunchedEffect(photo.id, PhotoViewer.showing == null) {
        if (picture == null) picture = PhotoStore.picture(photo, size)
        isWaiting = picture == null
        if (picture != null) shown.animateTo(1f, tween(200, easing = EaseOut))
    }
    val place = remember { arrayOfNulls<LayoutCoordinates>(1) }
    DisposableEffect(photo.id) {
        onDispose { if (PhotoViewer.places[photo.id] === place[0]) PhotoViewer.places -= photo.id }
    }
    val wash = colors.wash2
    Box(
        modifier.onPlaced {
            place[0] = it
            PhotoViewer.places[photo.id] = it
        }.clipToBounds().drawBehind {
            drawRect(wash)
            // While it flies to the viewer, or back, it is not here.
            if (PhotoViewer.away != photo.id) picture?.let { drawCovering(it, Rect(0f, 0f, this.size.width, this.size.height), shown.value) }
        },
        Alignment.Center,
    ) {
        if (picture == null) Icon(if (isWaiting) R.drawable.ic_arrow_circle_down else R.drawable.ic_image, size = 26.dp, tint = colors.ink4)
    }
}

/** The colour of a file's tile, by its kind. */
val AttachmentInfo.tint: Color get() = fileTint(filename, mimeType)

fun fileTint(filename: String, mimeType: String): Color = when (filename.substringAfterLast('.', "").lowercase()) {
    "pdf" -> Color(0xffe5484d)
    "xls", "xlsx", "csv", "numbers" -> Color(0xff1f9d57)
    "ppt", "pptx", "key" -> Color(0xffe0762b)
    "doc", "docx", "pages" -> Color(0xff2f6fe0)
    else -> if (isPhoto(filename, mimeType) || mimeType.startsWith("image/")) Color(0xff2f9fe0) else Color(0xff7d8797)
}
