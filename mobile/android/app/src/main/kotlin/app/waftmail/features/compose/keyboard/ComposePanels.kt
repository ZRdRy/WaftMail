package app.waftmail.features.compose.keyboard

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.ParentDataModifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.features.compose.ai.Polish.Sign
import app.waftmail.features.compose.keyboard.Keyboard.Panel
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.page.Sources
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.colors

/**
 * What stands in the keyboard's place while a tool is open. Changing from one panel to another slides in the
 * direction of their buttons. Panels stay as they were left, for as long as one of them is there.
 */
@Composable
fun ComposePanels(model: ComposeModel, sources: Sources) {
    val keyboard = model.keyboard
    val isThere by remember(keyboard) { derivedStateOf { keyboard.panel != null || keyboard.kept.value > 0f } }
    if (!isThere) return
    val room = LocalRoom.current
    var last by remember { mutableStateOf(keyboard.panel) }
    var seen by remember { mutableStateOf(emptyList<Panel>()) }
    keyboard.panel?.let {
        last = it
        if (it !in seen) seen = seen + it
    }
    Box(
        Modifier.fillMaxSize().background(panelsGround, RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp)).pointerInput(Unit) { detectTapGestures {} }
            .padding(start = room.left + 12.dp, end = room.right + 12.dp, top = 12.dp, bottom = maxOf(room.bottom, 12.dp)),
    ) {
        for (panel in seen) key(panel) {
            val isOpen = panel == last
            val shown by animateFloatAsState(if (isOpen) 1f else 0f, if (seen.size == 1) tween(0) else Motion.quick())
            val side = if (panel < (last ?: panel)) -24.dp else 24.dp
            if (isOpen || shown > 0f) Box(
                Modifier.graphicsLayer {
                    alpha = shown
                    translationX = side.toPx() * (1 - shown)
                },
            ) {
                when (panel) {
                    Panel.Format -> FormatPanel(model.editor)
                    Panel.Attachments -> AttachmentPanel(model, sources)
                    Panel.Ai -> WritingPanel(model)
                    Panel.Insert -> InsertPanel(model)
                }
            }
        }
    }
}

/** A display that is wider than a phone's has one half of a panel beside the other. */
internal val isPanelWide: Boolean @Composable get() = LocalRoom.current.width > 700.dp

/** On the small display of a phone that folds, a sign and its name stand side by side. */
internal val isPanelLow: Boolean @Composable get() = LocalRoom.current.height < 330.dp

/** How high a row of a [PanelGrid] is: that much, or a share of what is left, but at least [least]. */
internal class PanelRow private constructor(val height: Dp, val share: Float, val least: Dp) {
    constructor(height: Dp) : this(height, 0f, 0.dp)
    constructor(share: Float, least: Dp = 0.dp) : this(0.dp, share, least)
}

private data class Columns(val count: Int) : ParentDataModifier {
    override fun Density.modifyParentData(parentData: Any?) = this@Columns
}

/** How many columns of a [PanelGrid] a cell takes. */
internal fun Modifier.columns(count: Int): Modifier = then(Columns(count))

/** Cells in columns, with rows that share the height there is. */
@Composable
internal fun PanelGrid(columns: Int, vararg rows: PanelRow, modifier: Modifier = Modifier.fillMaxSize(), cells: @Composable () -> Unit) = Layout(cells, modifier) { views, constraints ->
    val gap = 8.dp.roundToPx()
    val width = constraints.maxWidth
    val height = constraints.maxHeight
    val left = height - gap * (rows.size - 1) - rows.sumOf { it.height.roundToPx() }
    val unit = maxOf(0, left) / maxOf(rows.sumOf { it.share.toDouble() }, 0.01)
    val heights = rows.map { if (it.share == 0f) it.height.roundToPx() else maxOf(it.least.roundToPx(), (it.share * unit).toInt()) }
    fun edge(column: Int) = (width + gap) * column / columns
    var row = 0
    var column = 0
    var y = 0
    val placed = views.map { view ->
        val span = minOf((view.parentData as? Columns)?.count ?: 1, columns)
        if (column + span > columns) {
            y += heights.getOrElse(row) { 0 } + gap
            row++
            column = 0
        }
        val x = edge(column)
        column += span
        Triple(view.measure(Constraints.fixed(maxOf(0, edge(column) - gap - x), heights.getOrElse(row) { 0 })), x, y)
    }
    layout(width, height) { placed.forEach { (cell, x, y) -> cell.place(x, y) } }
}

/** The ground of a cell: it darkens and gives a little under the finger. */
@Composable
internal fun PanelCell(
    modifier: Modifier = Modifier, corner: Dp = 16.dp, isOn: Boolean = false, label: String? = null, alignment: Alignment = Alignment.Center, onClick: () -> Unit,
    content: @Composable () -> Unit,
) {
    val source = remember { MutableInteractionSource() }
    val isPressed by source.collectIsPressedAsState()
    val given = remember { Animatable(0f) }
    LaunchedEffect(isPressed) { if (isPressed) given.animateTo(1f, tween(80, easing = EaseOut)) else given.animateTo(0f, Motion.standard()) }
    Box(
        modifier.graphicsLayer {
            scaleX = 1 - 0.045f * given.value
            scaleY = scaleX
        }.background(if (isPressed) colors.pick(0xffdfe4ed, 0x2bffffff) else panelGround, RoundedCornerShape(corner))
            .clickable(source, null, role = Role.Button, onClick = onClick)
            .semantics { if (isOn) selected = true }
            .then(if (label == null) Modifier else Modifier.clearAndSetSemantics { contentDescription = label }),
        alignment,
    ) { content() }
}

internal val panelsGround: Color @Composable get() = colors.pick(0xffeaedf3, 0xff202229)

/** That of a cell, on the panel's. */
internal val panelGround: Color @Composable get() = colors.pick(0xffffffff, 0x16ffffff)

/** A sign with its name below it. [isOn]: what it does is on at the caret. [speaks]: where there is little room, the sign says enough. */
@Composable
internal fun PanelCell(name: String, sign: Sign, modifier: Modifier = Modifier, isOn: Boolean = false, tint: Color = colors.ink, speaks: Boolean = false, onClick: () -> Unit) {
    val isLow = isPanelLow

    @Composable
    fun Sign(size: Dp) {
        val color = if (isOn) colors.brand else tint
        when (sign) {
            is Sign.Picture -> Icon(sign.icon, size = size, tint = color)
            is Sign.Letters -> Text(sign.letters, size = (size.value * 0.75f).sp, weight = Semibold, color = color, lines = 1)
        }
    }

    @Composable
    fun Name() = Text(name, size = 13.5.sp, color = if (isOn) colors.brand else colors.ink, lines = 1, autoSize = TextAutoSize.StepBased(10.sp, 13.5.sp, 0.5.sp))
    PanelCell(modifier, isOn = isOn, label = name, onClick = onClick) {
        if (isLow) {
            Row(Modifier.padding(horizontal = 4.dp), Arrangement.spacedBy(5.dp), Alignment.CenterVertically) {
                Sign(20.dp)
                if (!speaks) Name()
            }
        } else {
            Column(Modifier.padding(horizontal = 4.dp), Arrangement.spacedBy(3.dp), Alignment.CenterHorizontally) {
                Box(Modifier.height(26.dp), Alignment.Center) { Sign(24.dp) }
                Name()
            }
        }
    }
}

/** A sign with a name and a line of detail beside it. */
@Composable
internal fun PanelWideCell(name: String, detail: String, @DrawableRes icon: Int, modifier: Modifier = Modifier, isOn: Boolean = false, onClick: () -> Unit) =
    PanelCell(modifier, isOn = isOn, alignment = Alignment.CenterStart, onClick = onClick) {
        Row(Modifier.padding(horizontal = 15.dp), Arrangement.spacedBy(11.dp), Alignment.CenterVertically) {
            Icon(icon, size = 24.dp, tint = if (isOn) colors.brand else colors.ink)
            Column {
                Text(name, size = 15.5.sp, lines = 1)
                Text(detail, size = 13.sp, color = colors.ink3, lines = 1)
            }
        }
    }
