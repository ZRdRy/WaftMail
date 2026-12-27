package app.waftmail.features.search

import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.dp
import app.waftmail.ui.Deck
import app.waftmail.ui.LocalDeck
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.atBottomEdge
import app.waftmail.ui.colors
import app.waftmail.ui.fadedBottom
import app.waftmail.ui.floating

/** A field in a floating capsule with a round button beside it, at the bottom of a page or on the keyboard. */
@Composable
fun FieldBar(modifier: Modifier = Modifier, ground: Color = colors.paper, trailing: @Composable () -> Unit, field: @Composable RowScope.() -> Unit) = Box(
    modifier.fillMaxWidth().fadedBottom(ground).atBottomEdge().padding(start = 20.dp, end = 20.dp, top = 22.dp),
) {
    // Once the display stands half open the field is still the same one, and typed in.
    (LocalDeck.current ?: remember { Deck() }).bar.Show {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f).floating(CircleShape).heightIn(min = HEIGHT).padding(horizontal = 16.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
                content = field,
            )
            trailing()
        }
    }
}

private val HEIGHT = 48.dp

/**
 * A list with a [FieldBar] below it reaches to the bottom of the page. While the keyboard is up it ends at
 * the bar, so that what is typed in the list stays in view.
 */
@Composable
fun Modifier.aboveFieldBar(): Modifier {
    val room = LocalRoom.current
    return layout { list, constraints ->
        val keyboard = room.keyboard()
        val covered = if (keyboard > 0) maxOf(room.rise.roundToPx(), keyboard + 10.dp.roundToPx()) + HEIGHT.roundToPx() else 0
        val placed = list.measure(constraints.copy(minHeight = 0, maxHeight = maxOf(0, constraints.maxHeight - covered)))
        layout(placed.width, constraints.maxHeight) { placed.place(0, 0) }
    }
}

/** The end of such a list: its last row can be drawn up to above the bar. */
@Composable
fun BelowFieldBar() {
    val room = LocalRoom.current
    Layout(content = {}) { _, constraints ->
        layout(constraints.minWidth, (14.dp + if (room.keyboard() > 0) 0.dp else room.rise + HEIGHT).roundToPx()) {}
    }
}

/** The keyboard goes as soon as a finger moves the list. */
@Composable
fun LazyListState.HidesKeyboard() {
    val keyboard = LocalFocusManager.current
    LaunchedEffect(this) { interactionSource.interactions.collect { if (it is DragInteraction.Start) keyboard.clearFocus() } }
}
