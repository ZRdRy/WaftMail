package app.waftmail.features.mailbox

import android.content.ClipData
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Point
import android.graphics.Typeface
import android.text.TextPaint
import android.text.TextUtils
import android.view.View
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.waftmail.core.Folder
import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.MoveOption
import app.waftmail.stores.MoveTargets
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.Palette
import app.waftmail.ui.colors
import app.waftmail.ui.menus
import app.waftmail.ui.takenWhenHeld
import app.waftmail.ui.title
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** A place among the mailboxes that mail can be dragged to. */
sealed interface BoxPlace {
    data class Box(val role: FolderRole) : BoxPlace
    data class Own(val folder: Folder) : BoxPlace

    companion object {
        /** The box a page shows. */
        fun of(route: Route): BoxPlace? = (route as? Route.Mails)?.takeIf { it.list.folderId == null }?.let { Box(it.list.role) }
    }
}

/** Rows can be dragged where there is a page beside the list: with the mailboxes, or for the [DropBoard]. */
val ListPage.canDrag get() = (app.router.hasSidebar || app.router.isSideBySide) && role != FolderRole.Drafts

/** What goes along when a row is dragged: with a picked one, everything that is picked. */
private fun ListPage.dragged(thread: ThreadSummary) = if (isPicking && thread.id in picked) store.threads(picked) else listOf(thread)

/**
 * Those of the conversations that can go to a place: not what is there already, nor what the buttons and
 * menus of this list would not move there. A folder takes all of them or none.
 */
fun ListPage.movable(threads: List<ThreadSummary>, to: BoxPlace): List<ThreadSummary> = when (to) {
    is BoxPlace.Own -> if (option(threads, to.folder) == null) emptyList() else threads
    is BoxPlace.Box -> when (to.role) {
        FolderRole.Inbox -> threads.filter(::canPutBack)
        FolderRole.Archive -> threads.filter { canArchive(it) || it.isSpam || it.isTrash }
        FolderRole.Spam -> threads.filter { canReport() && !it.isSpam }
        FolderRole.Trash -> threads.filter { !it.isTrash }
        FolderRole.Starred -> threads.filter { !it.isStarred }
        FolderRole.Snoozed -> threads.filter(::canSnooze)
        else -> emptyList()
    }
}

private fun ListPage.move(threads: List<ThreadSummary>, to: BoxPlace) {
    val going = movable(threads, to)
    when (to) {
        is BoxPlace.Own -> option(going, to.folder)?.let { app.mail.move(going, it) }
        is BoxPlace.Box -> when (to.role) {
            FolderRole.Inbox -> putBack(going)
            FolderRole.Archive -> archive(going)
            FolderRole.Spam -> spam(going)
            FolderRole.Trash -> trash(going)
            FolderRole.Starred -> star(going, true)
            FolderRole.Snoozed -> app.router.present(SheetRoute.Snooze(going))
            else -> {}
        }
    }
}

/** Mail of several mailboxes goes to the folder of that name in each of them, if all have one. */
private fun option(threads: List<ThreadSummary>, folder: Folder): MoveOption? = MoveTargets.options(threads, app.folders, app.accounts)
    .firstOrNull { folder.id in (it.destination as? MoveOption.Destination.Folder)?.ids?.values.orEmpty() }

/** The mail that is being dragged. It stays in the app, so the places need not read it from what is dropped. */
object MailDrag {
    /** The rows it was taken from, which are pale meanwhile. */
    var rows by mutableStateOf(emptySet<String>())
        private set

    /** There is mail in the hand. */
    var isOn by mutableStateOf(false)
        private set
    var threads = emptyList<ThreadSummary>()
        private set
    private var page: ListPage? = null

    fun begin(view: View, page: ListPage, row: RowModel, colors: Palette) {
        val going = page.dragged(row.thread)
        if (!view.startDragAndDrop(ClipData.newPlainText("", ""), DragCard(view.context, row, going.size, colors), this, 0)) return
        this.page = page
        threads = going
        rows = going.mapTo(HashSet()) { it.id }
        isOn = true
        Haptic.hold()
    }

    /** The finger let go, or the drag was called off. */
    fun end() {
        isOn = false
        // Where it landed, `land` sees to the rows.
        if (threads.isNotEmpty()) rows = emptySet()
        threads = emptyList()
        page = null
    }

    fun canLand(on: BoxPlace): Boolean = page?.movable(threads, on)?.isNotEmpty() == true

    fun land(on: BoxPlace): Boolean {
        val page = page?.takeIf { canLand(on) } ?: return false
        val going = threads
        if (page.isPicking && going.all { it.id in page.picked }) page.stopPicking()
        threads = emptyList()
        this.page = null
        page.move(going, on)
        // Rows that leave the list stay pale until they are out.
        app.scope.launch {
            delay(800)
            if (threads.isEmpty()) rows = emptySet()
        }
        return true
    }
}

/** A row that is held and then moved comes along with the finger. Held only, it rises as a card first. */
@Composable
fun Modifier.dragsRows(page: ListPage): Modifier {
    val view = LocalView.current
    val palette = colors
    return takenWhenHeld(page, page::canDrag) { place ->
        val list = page.scroll.layoutInfo
        val y = place.y + list.viewportStartOffset
        val row = page.store.row(list.visibleItemsInfo.firstOrNull { y >= it.offset && y < it.offset + it.size }?.key as? String) ?: return@takenWhenHeld false
        menus.close()
        MailDrag.begin(view, page, row, palette)
        true
    }
}

/** Lights up under dragged mail that can go to this place, and takes it. */
@Composable
fun Modifier.takesMail(place: BoxPlace?, corner: Dp = 16.dp, inset: Dp = 4.dp): Modifier {
    if (place == null) return this
    var isOver by remember { mutableStateOf(false) }
    val lit by animateFloatAsState(if (isOver) 1f else 0f, tween(if (isOver) 120 else 240))
    val latest by rememberUpdatedState(place)
    val target = remember {
        object : DragAndDropTarget {
            override fun onEntered(event: DragAndDropEvent) {
                if (!MailDrag.canLand(latest)) return
                Haptic.tick()
                isOver = true
            }

            override fun onExited(event: DragAndDropEvent) {
                isOver = false
            }

            override fun onDrop(event: DragAndDropEvent): Boolean {
                isOver = false
                return MailDrag.land(latest)
            }

            override fun onEnded(event: DragAndDropEvent) {
                isOver = false
                MailDrag.end()
            }
        }
    }
    val color = colors.brand
    return dragAndDropTarget({ it.toAndroidDragEvent().localState === MailDrag }, target).drawWithContent {
        drawContent()
        if (lit <= 0f) return@drawWithContent
        val line = 2.5.dp.toPx()
        val room = inset.toPx()
        val size = Size(size.width - 2 * room, size.height - 2 * room)
        drawRoundRect(color, Offset(room, room), size, CornerRadius(corner.toPx()), alpha = 0.18f * lit)
        drawRoundRect(color, Offset(room + line / 2, room + line / 2), Size(size.width - line, size.height - line), CornerRadius(corner.toPx()), Stroke(line), lit)
    }
}

/** A conversation on its way, small enough not to hide where it goes. */
private class DragCard(context: Context, private val row: RowModel, private val count: Int, private val colors: Palette) : View.DragShadowBuilder() {
    private val unit = context.resources.displayMetrics.density
    private val edge = 14 * unit

    override fun onProvideShadowMetrics(size: Point, touch: Point) {
        size.set((230 * unit + 2 * edge).toInt(), (48 * unit + 2 * edge).toInt())
        touch.set((40 * unit + edge).toInt(), (size.y + 26 * unit).toInt().coerceAtMost(size.y - 1))
    }

    override fun onDrawShadow(canvas: Canvas) {
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        val words = TextPaint(Paint.ANTI_ALIAS_FLAG)
        canvas.translate(edge, edge)
        val width = 230 * unit
        val height = 48 * unit
        paint.color = colors.raised.toArgb()
        paint.setShadowLayer(9 * unit, 0f, 3 * unit, 0x40101a38)
        canvas.drawRoundRect(0f, 0f, width, height, 16 * unit, 16 * unit, paint)
        paint.clearShadowLayer()
        val left = 16 * unit
        val badge = if (count > 1) 30 * unit else 0f
        fun line(text: String, size: Float, baseline: Float, color: Int, weight: Int) {
            words.textSize = size * unit
            words.color = color
            words.typeface = Typeface.create(Typeface.DEFAULT, weight, false)
            canvas.drawText(TextUtils.ellipsize(text, words, width - 2 * left - badge, TextUtils.TruncateAt.END).toString(), left, baseline * unit, words)
        }
        line(row.who, 14f, 20f, colors.ink.toArgb(), 600)
        line(row.thread.title, 12.5f, 37f, colors.ink2.toArgb(), 400)
        if (count < 2) return
        paint.color = colors.brand.toArgb()
        canvas.drawCircle(width - 24 * unit, height / 2, 11 * unit, paint)
        words.color = Color.WHITE
        words.textSize = 12.5f * unit
        words.textAlign = Paint.Align.CENTER
        canvas.drawText(count.toString(), width - 24 * unit, height / 2 + 4.5f * unit, words)
    }
}
