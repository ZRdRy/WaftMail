package app.waftmail.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.ParentDataModifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.stores.app
import kotlin.math.roundToInt

/** A sheet, for what is on it. */
@Stable
class SheetControl(val id: String) {
    /** What is on it must not get lost by a slip of the finger. */
    var isHeld by mutableStateOf(false)

    fun close() = app.router.dismiss(id)
}

val LocalSheet = staticCompositionLocalOf<SheetControl?> { null }

/** The sheet stays while [isHeld], unless a button closes it. */
@Composable
fun HoldSheet(isHeld: Boolean) {
    val sheet = LocalSheet.current ?: return
    DisposableEffect(sheet, isHeld) {
        sheet.isHeld = isHeld
        onDispose { sheet.isHeld = false }
    }
}

/** The top of a sheet: close on the left, the title, and at most one more button. Without [hasButton] there is no way back at this point. */
@Composable
fun SheetHeader(
    title: String, modifier: Modifier = Modifier, @DrawableRes closeIcon: Int = R.drawable.ic_close, hasButton: Boolean = true, onClose: (() -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null,
) {
    val sheet = LocalSheet.current
    Layout(
        contents = listOf(
            { if (hasButton) RoundButton(closeIcon, if (closeIcon == R.drawable.ic_close) str(R.string.close) else str(R.string.back)) { onClose?.invoke() ?: sheet?.close() } },
            { Text(title, Modifier.semantics { heading() }, weight = Semibold, lines = 1, align = TextAlign.Center) },
            { trailing?.invoke() },
        ),
        modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 12.dp),
    ) { (front, middle, end), constraints ->
        val height = 44.dp.roundToPx()
        val loose = Constraints(maxWidth = constraints.maxWidth, maxHeight = height)
        val gap = 8.dp.roundToPx()
        val first = front.firstOrNull()?.measure(loose)
        val last = end.map { it.measure(loose) }
        val from = if (first == null) 0 else first.width + gap
        val to = constraints.maxWidth - maxOf(last.sumOf { it.width }, 0) - gap
        val name = middle.first().measure(loose.copy(maxWidth = maxOf(0, to - from)))
        layout(constraints.maxWidth, height) {
            first?.place(0, (height - first.height) / 2)
            var x = constraints.maxWidth
            last.asReversed().forEach {
                x -= it.width
                it.place(x, (height - it.height) / 2)
            }
            val centred = (constraints.maxWidth - name.width) / 2
            name.place(if (centred >= from && centred + name.width <= to) centred else from + (to - from - name.width) / 2, (height - name.height) / 2)
        }
    }
}

/** The buttons that stay at the bottom of a sheet. */
@Composable
fun SheetFooter(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally, content)
}

/**
 * What is on a sheet that is as tall as its content. What has no room on the screen, beside the keyboard
 * of a phone held sideways for example, scrolls; [footer] stays in view below it.
 */
@Composable
fun FittedSheet(header: @Composable () -> Unit = {}, footer: @Composable () -> Unit = {}, content: @Composable ColumnScope.() -> Unit) = SheetColumn {
    GivesWay(1, header)
    Column(Modifier.fillsSheet().verticalScroll(rememberScrollState()).fillMaxWidth(), content = content)
    GivesWay(2, footer)
    Box(Modifier.sheetBottom())
}

/**
 * The parts of a sheet, one below the other. The one that [fillsSheet] has the height the others leave. Where that
 * is less than [least], because of the keyboard on the small display of a phone that folds, others make room for it.
 */
@Composable
fun SheetColumn(modifier: Modifier = Modifier, least: Density.() -> Int = { 64.dp.roundToPx() }, isFull: Boolean = false, content: @Composable () -> Unit) {
    Layout(content, modifier.fillMaxWidth()) { parts, constraints ->
        val loose = constraints.copy(minWidth = 0, minHeight = 0)
        val placed = parts.map { if (it.parentData == Filling) null else it.measure(loose) }.toMutableList()
        val spares = parts.map { it.parentData as? Spare }
        var free = constraints.maxHeight - placed.sumOf { it?.height ?: 0 }
        val wanted = least()
        for (at in parts.indices.filter { spares[it] != null }.sortedBy { spares[it]?.rank }) {
            spares[at]?.isAway = free < wanted
            if (free < wanted) free += placed[at]?.height ?: 0
        }
        val heights = IntArray(parts.size) { ((placed[it]?.height ?: 0) * (spares[it]?.shown?.value ?: 1f)).roundToInt() }
        val filling = placed.indexOf(null)
        if (filling >= 0) {
            // As if they were gone already: with no height in between, what is typed in would lose its place.
            val rest = maxOf(0, free)
            heights[filling] = parts[filling].measure(loose.copy(minHeight = if (isFull) rest else 0, maxHeight = rest)).also { placed[filling] = it }.height
        }
        layout(constraints.maxWidth, if (isFull) constraints.maxHeight else minOf(constraints.maxHeight, heights.sum())) {
            var y = 0
            placed.forEachIndexed { at, part ->
                val shown = spares[at]?.shown?.value ?: 1f
                // The title leaves over the upper edge.
                if (shown == 1f) part?.place(0, y) else if (shown > 0f) part?.placeWithLayer(0, if (at == 0) heights[0] - part.height else y) { alpha = shown }
                y += heights[at]
            }
        }
    }
}

/** What scrolls in a [SheetColumn]. */
fun Modifier.fillsSheet(): Modifier = this then Filling

/** Goes away while a [SheetColumn] needs the room for what is typed in. Those with a low [rank] go first. */
@Composable
fun GivesWay(rank: Int, content: @Composable () -> Unit) {
    val spare = remember { Spare(rank) }
    spare.shown = animateFloatAsState(if (spare.isAway) 0f else 1f, Motion.quick())
    Column(spare) { content() }
}

private data object Filling : ParentDataModifier {
    override fun Density.modifyParentData(parentData: Any?) = this@Filling
}

private class Spare(val rank: Int) : ParentDataModifier {
    var isAway by mutableStateOf(false)
    var shown: State<Float>? = null

    override fun Density.modifyParentData(parentData: Any?) = this@Spare
}

/** What the system shows at the bottom, or the keyboard, below the content of a sheet. */
@Composable
fun Modifier.sheetBottom(): Modifier = fillMaxWidth().aboveKeyboard()
