package app.waftmail.mail

import android.graphics.pdf.PdfRenderer
import android.os.ParcelFileDescriptor
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animate
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.graphics.createBitmap
import app.waftmail.R
import app.waftmail.core.AttachmentInfo
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.SheetSize
import app.waftmail.stores.app
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.RoundButton
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.floating
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text
import java.io.File
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.math.sqrt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Shows files inside the app if it can, or else in another one. */
object FileViewer {
    /** [sender] is written below a photo. */
    suspend fun show(attachment: AttachmentInfo, file: File, sender: String) {
        val name = MailFiles.name(attachment)
        when {
            attachment.isPhoto -> PhotoViewer.show(listOf(attachment.photo()), 0, sender)
            MailFiles.type(attachment) == "application/pdf" || name.endsWith(".pdf", ignoreCase = true) -> if (!showPdf(file, name, attachment)) MailFiles.view(attachment)
            else -> MailFiles.view(attachment)
        }
    }

    /** Whether it could be opened: one with a password is up to another app. */
    suspend fun showPdf(file: File, name: String, attachment: AttachmentInfo? = null): Boolean {
        val document = PdfDocument.open(file) ?: return false
        app.router.present(SheetRoute.Own("pdf", SheetSize.Large) { PdfSheet(document, name, attachment) })
        return true
    }
}

/** The pages of a PDF, drawn by the system one after the other. */
class PdfDocument private constructor(private val source: PdfRenderer) {
    val count = source.pageCount

    /** How tall each is for its width, as far as they were looked at. */
    val shapes = mutableStateMapOf<Int, Float>()
    private var isClosed = false

    suspend fun draw(number: Int, width: Int): ImageBitmap? = withContext(desk) {
        if (isClosed) return@withContext null
        source.openPage(number).use { page ->
            val height = (width.toLong() * page.height / page.width.coerceAtLeast(1)).toInt().coerceIn(1, 3 * width)
            val picture = createBitmap(width, height)
            picture.eraseColor(android.graphics.Color.WHITE)
            page.render(picture, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
            picture.asImageBitmap()
        }
    }

    fun close() {
        app.scope.launch(desk) {
            if (!isClosed) source.close()
            isClosed = true
        }
    }

    companion object {
        /** The system draws only one page of a document at a time. */
        private val desk = Dispatchers.IO.limitedParallelism(1)

        suspend fun open(file: File): PdfDocument? = withContext(desk) {
            runCatching {
                val renderer = PdfRenderer(ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY))
                PdfDocument(renderer).also { document ->
                    val first = renderer.openPage(0).use { it.height.toFloat() / it.width.coerceAtLeast(1) }
                    document.shapes[0] = first
                }
            }.getOrNull()
        }
    }
}

@Composable
private fun PdfSheet(document: PdfDocument, name: String, attachment: AttachmentInfo?) = Column(Modifier.fillMaxSize()) {
    DisposableEffect(document) { onDispose(document::close) }
    SheetHeader(name) {
        if (attachment != null) {
            val menu = rememberMenu {
                item(text(R.string.save_to_downloads), R.drawable.ic_download) { MailFiles.save(listOf(attachment)) }
                item(text(R.string.share), R.drawable.ic_share) { MailFiles.share(attachment) }
                item(text(R.string.open_in_another_app), R.drawable.ic_open_in_new) { MailFiles.view(attachment) }
            }
            RoundButton(R.drawable.ic_share, str(R.string.share_2), menu.anchor, onClick = menu::open)
        }
    }
    Paper(document)
}

/** How large the pages are, and how far they were moved aside. */
@Stable
private class Desk(private val list: LazyListState, private val scope: CoroutineScope) {
    var zoom by mutableFloatStateOf(1f)
        private set
    var aside by mutableFloatStateOf(0f)
        private set

    /** For which size the pages are drawn. That waits until the fingers are off. */
    var drawnFor by mutableFloatStateOf(1f)
        private set
    var width = 0
    private var journey: Job? = null

    private fun reach(zoom: Float) = width * (zoom - 1) / 2

    fun moveAside(by: Float) {
        aside = (aside + by).coerceIn(-reach(zoom), reach(zoom))
    }

    /** What is under the fingers stays there. */
    fun by(focus: Offset, pan: Offset, change: Float) {
        val before = zoom
        zoom = (zoom * change).coerceIn(1f, 5f)
        val real = zoom / before
        val middle = focus.x - width / 2f
        aside = (middle - (middle - aside) * real + pan.x).coerceIn(-reach(zoom), reach(zoom))
        val item = list.layoutInfo.visibleItemsInfo.lastOrNull { it.offset <= focus.y } ?: return
        val inside = (focus.y - item.offset) * real
        list.requestScrollToItem(item.index, (inside - focus.y - pan.y).roundToInt())
    }

    fun settle() {
        drawnFor = zoom
    }

    fun toggle(focus: Offset) {
        journey?.cancel()
        journey = scope.launch {
            animate(zoom, if (zoom > 1.05f) 1f else 2.4f, animationSpec = Motion.standard()) { now, _ -> by(focus, Offset.Zero, now / zoom) }
            settle()
        }
    }
}

@Composable
private fun ColumnScope.Paper(document: PdfDocument) {
    val list = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val desk = remember { Desk(list, scope) }
    val room = LocalRoom.current
    Box(Modifier.weight(1f).fillMaxWidth().clipToBounds().onSizeChanged { desk.width = it.width }) {
        LazyColumn(
            Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures(onDoubleTap = desk::toggle) }.pointerInput(Unit) { looksCloser(desk) },
            list, PaddingValues(top = 4.dp, bottom = room.bottom + 20.dp), verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            items(document.count) { Page(document, it, desk) }
        }
        PageNumber(list, document.count, Modifier.align(Alignment.BottomCenter).padding(bottom = room.bottom + 16.dp))
    }
}

private suspend fun PointerInputScope.looksCloser(desk: Desk) = awaitEachGesture {
    awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
    while (true) {
        val event = awaitPointerEvent(PointerEventPass.Initial)
        val fingers = event.changes.count { it.pressed }
        if (fingers == 0) break
        if (fingers > 1) {
            desk.by(event.calculateCentroid(useCurrent = false), event.calculatePan(), event.calculateZoom())
            event.changes.forEach { it.consume() }
        } else if (desk.zoom > 1f) {
            // Up and down is the list's.
            desk.moveAside(event.changes.first { it.pressed }.positionChange().x)
        }
    }
    desk.settle()
}

/** Of one page, however far it is pulled up: that is 48 MB already. */
private const val MOST_PIXELS = 12_000_000f

@Composable
private fun Page(document: PdfDocument, number: Int, desk: Desk) {
    var picture by remember { mutableStateOf<ImageBitmap?>(null) }
    var width by remember { mutableFloatStateOf(0f) }
    val shape = document.shapes[number] ?: document.shapes[0] ?: 1.414f
    val wanted = (width * desk.drawnFor).coerceAtMost(sqrt(MOST_PIXELS / shape)).roundToInt()
    LaunchedEffect(wanted) {
        if (wanted <= 0 || picture?.width == wanted) return@LaunchedEffect
        document.draw(number, wanted)?.let {
            document.shapes[number] = it.height.toFloat() / it.width
            picture = it
        }
    }
    val margin = 12.dp
    Box(
        Modifier.layout { content, constraints ->
            val whole = constraints.maxWidth
            val base = whole - 2 * margin.roundToPx()
            width = base.toFloat()
            val size = IntSize((base * desk.zoom).roundToInt(), (base * desk.zoom * shape).roundToInt())
            val placed = content.measure(Constraints.fixed(size.width, size.height))
            layout(whole, size.height) { placed.place((whole - size.width) / 2 + desk.aside.roundToInt(), 0) }
        }.drawBehind {
            drawRect(Color.White)
            picture?.let { drawImage(it, dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()), filterQuality = FilterQuality.Medium) }
        },
    )
}

/** Says which page this is while the reader goes through them. */
@Composable
private fun PageNumber(list: LazyListState, count: Int, modifier: Modifier) {
    if (count < 2) return
    val number by remember {
        derivedStateOf {
            val info = list.layoutInfo
            val middle = (info.viewportStartOffset + info.viewportEndOffset) / 2
            (info.visibleItemsInfo.minByOrNull { abs(it.offset + it.size / 2 - middle) }?.index ?: 0) + 1
        }
    }
    var isShown by remember { mutableStateOf(true) }
    LaunchedEffect(list.isScrollInProgress) {
        if (list.isScrollInProgress) isShown = true else {
            delay(1200)
            isShown = false
        }
    }
    AnimatedVisibility(isShown, modifier, enter = fadeIn(), exit = fadeOut()) {
        Box(Modifier.floating(CircleShape).padding(horizontal = 13.dp, vertical = 7.dp)) { Text("$number / $count", size = 13.5.sp, color = colors.ink2, hasEvenDigits = true) }
    }
}
