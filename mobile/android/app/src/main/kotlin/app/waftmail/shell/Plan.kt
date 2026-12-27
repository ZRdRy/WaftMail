package app.waftmail.shell

import androidx.compose.runtime.Immutable
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpRect
import androidx.compose.ui.unit.coerceIn
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import app.waftmail.stores.SheetSize
import app.waftmail.ui.Fold
import kotlin.math.abs

enum class Form {
    /** One page at a time, as on a phone. */
    OnePage,

    /** The lists on the left, what was opened from them on the right; so is a book that is half open. */
    TwoPages,

    /** Half open and stood up: the mail faces the reader, the lists lie under the hand. */
    Laptop,

    /** The mailboxes, a list and a letter. */
    ThreeColumns,
}

/** Where everything stands in a window of a certain shape. */
@Immutable
data class Plan(
    val width: Dp, val height: Dp, val form: Form,
    /** The lists, or the only page there is. */
    val left: DpRect,
    /** What was opened from them. */
    val right: DpRect? = null, val sidebar: DpRect? = null,
    /** The one the display is bent at. */
    val fold: Fold? = null,
) {
    /** The AI is asked on the left page, beside the letter. A laptop has its keyboard there. */
    val asksOnPage get() = right != null && form != Form.Laptop

    /** On less, the letter that is answered would be too narrow beside the answer. */
    val writesOnPage get() = asksOnPage && width >= 740.dp && height >= 480.dp

    /** The line between the lists and the letter can be moved. */
    val hasDivider get() = right != null && form != Form.Laptop && fold == null

    /** Sheets hang at the bottom, over the whole width. Else they are cards in the middle. */
    val isSmall get() = width < 600.dp

    /** Where in the window sheets may stand. */
    fun roomForSheets(size: SheetSize, isWriting: Boolean): DpRect = when {
        size == SheetSize.Full -> DpRect(0.dp, 0.dp, width, height)
        // A message takes both halves: the text stands upright, what it is written with lies under the hand.
        form == Form.Laptop -> if (isWriting) DpRect(0.dp, 0.dp, width, height) else left
        fold != null && right != null -> right
        else -> DpRect(0.dp, 0.dp, width, height)
    }
}

/** The narrowest pages there are to be. */
private val LEAST_LIST = 280.dp
private val LEAST_LETTER = 340.dp

/** [listWidth]: what the user made of it, if they did. */
fun plan(width: Dp, height: Dp, folds: List<Fold> = emptyList(), listWidth: Dp? = null): Plan {
    val bent = folds.firstOrNull { it.isBent }
    if (bent != null && !bent.isUpright && bent.start >= 240.dp && height - bent.end >= 240.dp) {
        return Plan(width, height, Form.Laptop, DpRect(0.dp, bent.end, width, height), DpRect(0.dp, 0.dp, width, bent.start), fold = bent)
    }
    // Each page on its own half: nothing runs across the gutter of a book.
    if (bent != null && bent.isUpright && bent.start >= LEAST_LIST && width - bent.end >= LEAST_LIST) {
        return Plan(width, height, Form.TwoPages, DpRect(0.dp, 0.dp, bent.start, height), DpRect(bent.end, 0.dp, width, height), fold = bent)
    }
    if (width < 600.dp || height < 480.dp && width < 700.dp) return Plan(width, height, Form.OnePage, DpRect(0.dp, 0.dp, width, height))
    val folded = folds.filter { it.isUpright }
    if (width < 1000.dp) {
        val (end, begin) = edge(listWidth?.coerceIn(LEAST_LIST, width - LEAST_LETTER) ?: (width * 0.42f).coerceIn(LEAST_LIST, 380.dp), folded)
        return Plan(width, height, Form.TwoPages, DpRect(0.dp, 0.dp, end, height), DpRect(begin, 0.dp, width, height))
    }
    val (sideEnd, listBegin) = edge((width * 0.25f).coerceIn(264.dp, 330.dp), folded)
    val most = width - listBegin - LEAST_LETTER
    val (end, begin) = edge(listBegin + (listWidth?.coerceIn(LEAST_LIST, most) ?: (width * 0.3f).coerceIn(320.dp, 410.dp)), folded)
    return Plan(
        width, height, Form.ThreeColumns, DpRect(listBegin, 0.dp, end, height), DpRect(begin, 0.dp, width, height), DpRect(0.dp, 0.dp, sideEnd, height),
    )
}

/** Where one page ends and the next begins: at the crease of the display, if there is one near. */
private fun edge(wanted: Dp, folds: List<Fold>): Pair<Dp, Dp> {
    val near = folds.filter { (it.start + it.end) / 2 - wanted in (-48).dp..48.dp }.minByOrNull { abs(((it.start + it.end) / 2 - wanted).value) }
    return if (near == null) wanted to wanted else near.start to near.end
}

/** Where a sheet stands and how high it may be. */
@Immutable
data class SheetPlace(
    val left: Dp, val width: Dp, val top: Dp, val bottom: Dp,
    /** The free space around one that is not as high as the window. */
    val margin: Dp,
    /** It hangs in the middle of the room, instead of at the bottom. */
    val isCard: Boolean,
) {
    val most get() = bottom - top
}

/** [top] and [bottom]: how much of the window the system takes there. */
fun Plan.place(size: SheetSize, isWriting: Boolean, top: Dp, bottom: Dp): SheetPlace {
    val room = roomForSheets(size, isWriting)
    if (size == SheetSize.Full) return SheetPlace(room.left, room.width, room.top, room.bottom, 0.dp, false)
    val isAtTop = room.top <= 0.dp
    val isAtBottom = room.bottom >= height
    if (form == Form.Laptop) {
        // It fills its half of the display, up to where that is comfortable to read.
        val width = minOf(room.width, 680.dp)
        return SheetPlace(room.left + (room.width - width) / 2, width, room.top + if (isAtTop) top + 8.dp else 10.dp, room.bottom, 8.dp, false)
    }
    if (isSmall || height < 480.dp) {
        val width = minOf(room.width, 640.dp)
        return SheetPlace(room.left + (room.width - width) / 2, width, room.top + if (isAtTop) top + 10.dp else 10.dp, room.bottom, 8.dp, false)
    }
    val width = minOf(room.width - 32.dp, if (size == SheetSize.Large) 600.dp else 480.dp)
    val high = minOf(room.height - (if (isAtTop) top else 0.dp) - (if (isAtBottom) bottom else 0.dp) - 48.dp, 860.dp)
    val middle = (room.top + top + room.bottom - bottom) / 2
    return SheetPlace(room.left + (room.width - width) / 2, width, middle - high / 2, middle + high / 2, 0.dp, true)
}
