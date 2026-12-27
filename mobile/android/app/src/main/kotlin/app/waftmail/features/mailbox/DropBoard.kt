package app.waftmail.features.mailbox

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.core.FolderRole
import app.waftmail.stores.SwipeAction
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.cssColor
import app.waftmail.ui.icon
import app.waftmail.ui.text
import app.waftmail.ui.tint
import app.waftmail.ui.title

/** One of the places on the board. */
private class Spot(val place: BoxPlace, val title: String, val color: Color, @param:DrawableRes val icon: Int? = null) {
    /** Where it is in the window, in pixels. */
    var bounds = Rect.Zero
}

/** The boxes that the mail in the hand can go to, named after what that does. */
private fun boxes(): List<Spot> = listOf(
    Spot(BoxPlace.Box(FolderRole.Inbox), text(FolderRole.Inbox.title), Color(0xff2563eb), FolderRole.Inbox.icon),
    Spot(BoxPlace.Box(FolderRole.Archive), text(SwipeAction.Archive.title), SwipeAction.Archive.tint, SwipeAction.Archive.icon),
    Spot(BoxPlace.Box(FolderRole.Snoozed), text(SwipeAction.Snooze.title), SwipeAction.Snooze.tint, SwipeAction.Snooze.icon),
    Spot(BoxPlace.Box(FolderRole.Starred), text(SwipeAction.Star.title), SwipeAction.Star.tint, SwipeAction.Star.icon),
    Spot(BoxPlace.Box(FolderRole.Trash), text(SwipeAction.Trash.title), SwipeAction.Trash.tint, SwipeAction.Trash.icon),
    Spot(BoxPlace.Box(FolderRole.Spam), text(FolderRole.Spam.title), Color(0xff6b7280), FolderRole.Spam.icon),
).filter { MailDrag.canLand(it.place) }

/** The folders it can go to, those used last first. */
private suspend fun folders(brand: Color): List<Spot> = MoveChoices.of(MailDrag.threads).let { it.recent + it.folders }.mapNotNull { choice ->
    val folder = choice.folderIds.firstNotNullOfOrNull(app::folder) ?: return@mapNotNull null
    Spot(BoxPlace.Own(folder), choice.name, cssColor(choice.color) ?: brand)
}

/**
 * Where the mailboxes have no column of their own, the page beside the list becomes a board while mail is in
 * the hand: what is dropped on one of its places goes there. Otherwise nothing of it is to be seen.
 */
@Composable
fun DropBoard() {
    var boxes by remember { mutableStateOf(emptyList<Spot>()) }
    var folders by remember { mutableStateOf(emptyList<Spot>()) }
    var over by remember { mutableStateOf<Spot?>(null) }
    val brand = colors.brand
    LaunchedEffect(MailDrag.isOn) {
        if (!MailDrag.isOn) return@LaunchedEffect
        folders = emptyList()
        boxes = boxes()
        folders = folders(brand)
    }
    // It hears the whole drag: something that came up only after that has begun would hear nothing.
    val target = remember {
        object : DragAndDropTarget {
            override fun onMoved(event: DragAndDropEvent) {
                val finger = event.toAndroidDragEvent().let { Offset(it.x, it.y) }
                val now = (boxes + folders).firstOrNull { finger in it.bounds }
                if (now != null && now !== over) Haptic.tick()
                over = now
            }

            override fun onExited(event: DragAndDropEvent) {
                over = null
            }

            override fun onDrop(event: DragAndDropEvent) = over?.let { MailDrag.land(it.place) } ?: false

            override fun onEnded(event: DragAndDropEvent) {
                over = null
                MailDrag.end()
            }
        }
    }
    val shown = animateFloatAsState(if (MailDrag.isOn) 1f else 0f, Motion.standard())
    val isThere by remember { derivedStateOf { MailDrag.isOn || shown.value > 0f } }
    Box(Modifier.fillMaxSize().dragAndDropTarget({ it.toAndroidDragEvent().localState === MailDrag }, target).clearAndSetSemantics {}) {
        if (isThere) Board(boxes, folders, over) { shown.value }
    }
}

@Composable
private fun Board(boxes: List<Spot>, folders: List<Spot>, over: Spot?, shown: () -> Float) {
    val room = LocalRoom.current
    val isWide = room.width >= 600.dp
    val inARow = if (isWide) maxOf(boxes.size, 1) else 3
    val foldersInARow = if (isWide) 4 else 2
    // As many as there is room for.
    val left = room.height - room.top - room.bottom - 60.dp - (BOX + GAP) * ((boxes.size + inARow - 1) / inARow)
    val rows = (left / (FOLDER + GAP)).toInt().coerceIn(0, 4)
    Column(
        Modifier.fillMaxSize().graphicsLayer { alpha = shown() }.background(colors.group)
            .padding(start = room.left + 16.dp, end = room.right + 16.dp, top = room.top + 16.dp, bottom = room.bottom + 16.dp)
            .graphicsLayer {
                scaleX = 0.94f + 0.06f * shown()
                scaleY = scaleX
            },
        Arrangement.spacedBy(GAP, Alignment.CenterVertically),
    ) {
        for (row in boxes.chunked(inARow)) Places(row, inARow) { spot, place -> BoxSpot(spot, spot === over, place) }
        if (folders.isNotEmpty()) Spacer(Modifier.height(4.dp))
        for (row in folders.take(rows * foldersInARow).chunked(foldersInARow)) Places(row, foldersInARow) { spot, place -> FolderSpot(spot, spot === over, place) }
    }
}

private val BOX = 112.dp
private val FOLDER = 54.dp
private val GAP = 10.dp

@Composable
private fun Places(row: List<Spot>, inARow: Int, content: @Composable (Spot, Modifier) -> Unit) = Row(horizontalArrangement = Arrangement.spacedBy(GAP)) {
    for (spot in row) content(spot, Modifier.weight(1f).onPlaced { spot.bounds = it.boundsInRoot() })
    repeat(inARow - row.size) { Spacer(Modifier.weight(1f)) }
}

/** The place under the finger takes on its colour, and comes a little nearer. */
@Composable
private fun BoxSpot(spot: Spot, isOver: Boolean, modifier: Modifier) {
    val lit by animateFloatAsState(if (isOver) 1f else 0f, Motion.quick())
    val card = colors.card
    val ink = colors.ink2
    Column(
        modifier.graphicsLayer { scaleX = 1 + 0.04f * lit; scaleY = scaleX }.background(lerp(card, spot.color, lit), RoundedCornerShape(24.dp)).height(BOX),
        Arrangement.spacedBy(9.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        Box(Modifier.size(44.dp).background(lerp(spot.color, Color.White, lit), CircleShape), Alignment.Center) {
            spot.icon?.let { Icon(it, size = 25.dp, tint = lerp(Color.White, spot.color, lit)) }
        }
        Text(spot.title, Modifier.padding(horizontal = 6.dp), 14.5.sp, Semibold, lerp(ink, Color.White, lit), lines = 1)
    }
}

@Composable
private fun FolderSpot(spot: Spot, isOver: Boolean, modifier: Modifier) {
    val lit by animateFloatAsState(if (isOver) 1f else 0f, Motion.quick())
    Row(
        modifier.graphicsLayer { scaleX = 1 + 0.03f * lit; scaleY = scaleX }.background(lerp(colors.card, spot.color, lit), RoundedCornerShape(18.dp)).height(FOLDER).padding(horizontal = 16.dp),
        Arrangement.spacedBy(11.dp), Alignment.CenterVertically,
    ) {
        Box(Modifier.size(12.dp).background(lerp(spot.color, Color.White, lit), CircleShape))
        Text(spot.title, Modifier.weight(1f), 15.sp, color = lerp(colors.ink, Color.White, lit), lines = 1)
    }
}
