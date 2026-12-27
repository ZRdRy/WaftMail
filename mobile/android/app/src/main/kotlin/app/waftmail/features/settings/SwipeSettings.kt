package app.waftmail.features.settings

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.stores.SwipeAction
import app.waftmail.stores.app
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellPage
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.colors
import app.waftmail.ui.icon
import app.waftmail.ui.str
import app.waftmail.ui.tint
import app.waftmail.ui.title

/** What swiping a row in a list does, with a picture of each side. */
@Composable
fun SwipeSettings() {
    val prefs = app.prefs
    CellPage(str(R.string.swipe_actions), beside = {
        CellGroup(str(R.string.swipe_left)) {
            Side(prefs.swipeLeftFull, prefs.swipeLeftSecond) { full, second ->
                prefs.swipeLeftFull = full
                prefs.swipeLeftSecond = second
            }
        }
        CellGroup(str(R.string.swipe_right)) {
            Side(prefs.swipeRightFull, prefs.swipeRightSecond) { full, second ->
                prefs.swipeRightFull = full
                prefs.swipeRightSecond = second
            }
        }
    }) {
        CellGroup {
            val left = @Composable { modifier: Modifier -> SwipePicture(listOf(prefs.swipeLeftSecond, prefs.swipeLeftFull), isLeft = true, modifier) }
            val right = @Composable { modifier: Modifier -> SwipePicture(listOf(prefs.swipeRightFull, prefs.swipeRightSecond), isLeft = false, modifier) }
            // Beside each other in one column that is as wide as two phones.
            if (LocalRoom.current.width in 560.dp..<720.dp) {
                Row(Modifier.padding(14.dp), Arrangement.spacedBy(14.dp)) {
                    left(Modifier.weight(1f))
                    right(Modifier.weight(1f))
                }
            } else {
                Column(Modifier.padding(14.dp), Arrangement.spacedBy(10.dp)) {
                    left(Modifier)
                    right(Modifier)
                }
            }
        }
    }
}

/** Two buttons that do the same are no use: choosing what the other one does swaps them. */
@Composable
private fun Side(full: SwipeAction, second: SwipeAction, onChoose: (full: SwipeAction, second: SwipeAction) -> Unit) {
    val choices = SwipeAction.entries.map { it to str(it.title) }
    ChoiceCell(str(R.string.full_swipe), choices, full) { onChoose(it, if (it == second) full else second) }
    ChoiceCell(str(R.string.middle_button), choices, second) { onChoose(if (it == full) second else full, it) }
}

/** A row pushed aside, with the two buttons it uncovers there. */
@Composable
private fun SwipePicture(buttons: List<SwipeAction>, isLeft: Boolean, modifier: Modifier) {
    val words = (if (isLeft) str(R.string.swipe_left) else str(R.string.swipe_right)) + ": " + buttons.map { str(it.title) }.joinToString()
    Row(modifier.fillMaxWidth().height(56.dp).clearAndSetSemantics { contentDescription = words }, Arrangement.spacedBy(6.dp)) {
        if (isLeft) RowPicture(Modifier.weight(1f))
        for (action in buttons) ActionTile(action)
        if (!isLeft) RowPicture(Modifier.weight(1f))
    }
}

@Composable
private fun ActionTile(action: SwipeAction) {
    val tint by animateColorAsState(action.tint, Motion.quick())
    Box(Modifier.size(56.dp).background(tint, RoundedCornerShape(22.dp)), Alignment.Center) {
        AnimatedContent(action, transitionSpec = { fadeIn(Motion.quick()) + scaleIn(Motion.quick(), 0.6f) togetherWith fadeOut(Motion.quick()) + scaleOut(Motion.quick(), 0.6f) }) {
            Icon(it.icon, size = 24.dp, tint = Color.White)
        }
    }
}

@Composable
private fun RowPicture(modifier: Modifier) {
    val line = colors.wash2
    Canvas(modifier.fillMaxHeight().background(colors.wash, RoundedCornerShape(18.dp))) {
        drawCircle(Color(0xff9cc4ff), 13.5.dp.toPx(), Offset(25.5.dp.toPx(), 27.5.dp.toPx()))
        val from = 48.dp.toPx()
        val room = size.width - from - 14.dp.toPx()
        drawRoundRect(line, Offset(from, 14.dp.toPx()), Size(room, 7.dp.toPx()), CornerRadius(3.5.dp.toPx()))
        drawRoundRect(line, Offset(from, 29.dp.toPx()), Size(room * 0.62f, 7.dp.toPx()), CornerRadius(3.5.dp.toPx()))
    }
}
