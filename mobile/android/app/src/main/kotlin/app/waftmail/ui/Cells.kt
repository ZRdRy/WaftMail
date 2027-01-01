package app.waftmail.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.MeasurePolicy
import androidx.compose.ui.layout.ParentDataModifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R

val CardShape = RoundedCornerShape(24.dp)

/** The ground of a card where it lies: on a sheet it is a little lighter than on a page. */
val cardColor: Color
    @Composable get() = if (LocalOnSheet.current) colors.sheetCard else colors.card

/**
 * Rows on one card, with a heading above and a word of explanation below: the mailboxes page, settings
 * and most sheets are made of these. Between two rows it draws a line, which starts at their `cellInset`.
 */
@Composable
fun CellGroup(
    header: String? = null, footer: String? = null, modifier: Modifier = Modifier, footerColor: Color = colors.ink3, bottom: Dp = 22.dp,
    accessory: (@Composable () -> Unit)? = null, content: @Composable () -> Unit,
) {
    Column(modifier.padding(start = 16.dp, end = 16.dp, bottom = bottom)) {
        if (header != null || accessory != null) {
            Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, bottom = 7.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(header.orEmpty(), Modifier.weight(1f).semantics { heading() }, 13.sp, Semibold, colors.ink2)
                accessory?.invoke()
            }
        }
        LinedColumn(Modifier.clip(CardShape).background(cardColor), content)
        if (footer != null) Text(footer, Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp), 13.sp, color = footerColor, lineSpacing = 2.5f)
    }
}

/** Puts its children below each other with a line between them. Those without a height have none. For rows of a group that come and go together. */
@Composable
fun LinedColumn(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val color = colors.hairline
    // Written while the rows are placed and read right after that, when they are drawn.
    val lines = remember { mutableListOf<Pair<Int, Float>>() }
    Layout(content, modifier.drawWithContent {
        drawContent()
        val end = size.width - 16.dp.toPx()
        for ((y, inset) in lines) drawLine(color, Offset(inset, y.toFloat()), Offset(end, y.toFloat()), 0.5.dp.toPx())
    }) { rows, constraints ->
        val placed = rows.map { it.measure(constraints.copy(minWidth = constraints.maxWidth, minHeight = 0)) }
        layout(constraints.maxWidth, placed.sumOf { it.height }) {
            lines.clear()
            var y = 0
            placed.forEachIndexed { at, row ->
                if (y > 0 && row.height > 0) lines += y to ((rows[at].parentData as? CellInset)?.inset ?: 16.dp).toPx()
                row.place(0, y)
                y += row.height
            }
        }
    }
}

private data class CellInset(val inset: Dp) : ParentDataModifier {
    override fun Density.modifyParentData(parentData: Any?) = this@CellInset
}

/** Where the line above this row of a group starts. */
fun Modifier.cellInset(inset: Dp): Modifier = then(CellInset(inset))

/**
 * One row of a group: an icon, a title with an optional second line, and what is at its end. With an
 * [onClick] it is a button.
 */
@Composable
fun Cell(
    title: String, detail: String? = null, modifier: Modifier = Modifier, color: Color = LocalInk.current, detailColor: Color = colors.ink3,
    lines: Int = Int.MAX_VALUE, isEnabled: Boolean = true, icon: (@Composable () -> Unit)? = null, onLongClick: (() -> Unit)? = null,
    onClick: (() -> Unit)? = null, trailing: (@Composable RowScope.() -> Unit)? = null,
) {
    Row(
        modifier.cellInset(if (icon == null) 16.dp else 58.dp)
            .then(if (onClick == null) Modifier else Modifier.tappable(isEnabled, onLongClick = onLongClick, onClick = onClick))
            .fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 16.dp, vertical = if (detail == null) 9.dp else 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            icon()
            Spacer(Modifier.width(12.dp))
        }
        Layout(
            {
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(title, color = color, lines = lines)
                    if (detail != null) Text(detail, size = 13.sp, color = detailColor, lineSpacing = 2f)
                }
                if (trailing != null) Row(Modifier.padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically, content = trailing)
            },
            Modifier.weight(1f), WordsAndEnd,
        )
    }
}

/** What stands at the end of a cell has the room it wants, as long as no word before it has to be broken for that. */
private val WordsAndEnd = MeasurePolicy { parts, constraints ->
    val width = constraints.maxWidth
    val end = parts.getOrNull(1)?.run { measure(Constraints(maxWidth = maxOf(width - parts[0].minIntrinsicWidth(Constraints.Infinity), width / 3))) }
    val words = parts[0].measure(Constraints.fixedWidth(width - (end?.width ?: 0)))
    val height = maxOf(words.height, end?.height ?: 0)
    layout(width, height) {
        words.place(0, (height - words.height) / 2)
        end?.place(width - end.width, (height - end.height) / 2)
    }
}

enum class Mark { None, Forward, Choice, Tick }

/** The value and the arrow at the end of a cell that leads somewhere. */
@Composable
fun CellValue(text: String? = null, mark: Mark = Mark.Forward, maxWidth: Dp = 200.dp) {
    Row(Modifier.widthIn(max = maxWidth), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
        if (text != null) Text(text, Modifier.weight(1f, false).padding(end = 2.dp), 16.sp, color = colors.ink3, lines = 1, hasEvenDigits = true)
        when (mark) {
            Mark.None -> {}
            Mark.Forward -> Icon(R.drawable.ic_chevron_right, size = 20.dp, tint = colors.ink4)
            Mark.Choice -> Icon(R.drawable.ic_unfold_more, size = 19.dp, tint = colors.ink4)
            Mark.Tick -> Icon(R.drawable.ic_check, size = 22.dp, tint = colors.brand)
        }
    }
}

/** A white symbol on a small coloured tile, as in the system's settings. */
@Composable
fun TileIcon(@DrawableRes icon: Int, color: Color) {
    Box(Modifier.size(30.dp).background(color, RoundedCornerShape(9.dp)), Alignment.Center) { Icon(icon, size = 19.dp, tint = Color.White) }
}

/** A plain symbol at the front of a cell. */
@Composable
fun CellIcon(@DrawableRes icon: Int, color: Color = colors.brand) {
    Box(Modifier.width(30.dp), Alignment.Center) { Icon(icon, size = 23.dp, tint = color) }
}

/** What this row leads to is open beside it. */
@Composable
fun Modifier.marked(isOpen: Boolean): Modifier =
    if (isOpen) background(colors.brand.copy(alpha = 0.1f)).semantics { selected = true } else this

/** A switch in a cell. */
@Composable
fun ToggleCell(
    title: String, detail: String? = null, isOn: Boolean, isEnabled: Boolean = true, detailColor: Color = colors.ink3, icon: (@Composable () -> Unit)? = null,
    onChange: (Boolean) -> Unit,
) {
    Row(
        Modifier.cellInset(if (icon == null) 16.dp else 58.dp).alpha(if (isEnabled) 1f else 0.45f)
            .toggleable(isOn, null, darkening(), isEnabled, Role.Switch) {
                Haptic.tick()
                onChange(it)
            }
            .fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 16.dp, vertical = if (detail == null) 9.dp else 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            icon()
            Spacer(Modifier.width(12.dp))
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(title)
            if (detail != null) Text(detail, size = 13.sp, color = detailColor, lineSpacing = 2f)
        }
        Spacer(Modifier.width(12.dp))
        Switch(isOn)
    }
}

/** Only the picture of a switch; what it stands in is what is tapped. */
@Composable
fun Switch(isOn: Boolean, modifier: Modifier = Modifier) {
    val on by animateFloatAsState(if (isOn) 1f else 0f, Motion.quick())
    val off = colors.pick(0x2b787880, 0x52787880)
    val full = colors.toggleOn
    Canvas(modifier.size(54.dp, 30.dp)) {
        val height = size.height
        drawRoundRect(lerp(off, full, on), cornerRadius = CornerRadius(height / 2))
        val inset = 2.5.dp.toPx()
        val thumb = Size(30.dp.toPx(), height - 2 * inset)
        val x = inset + (size.width - thumb.width - 2 * inset) * on
        drawRoundRect(Color(0x22000000), Offset(x, inset + 1.dp.toPx()), thumb, CornerRadius(thumb.height / 2))
        drawRoundRect(Color.White, Offset(x, inset), thumb, CornerRadius(thumb.height / 2))
    }
}

/** The same card drawn row by row, for lists that can be long. */
@Composable
fun Modifier.cardRow(isFirst: Boolean, isLast: Boolean, inset: Dp = 58.dp, margin: Dp = 16.dp, color: Color = cardColor): Modifier {
    val line = colors.hairline
    val shape = RoundedCornerShape(if (isFirst) 24.dp else 0.dp, if (isFirst) 24.dp else 0.dp, if (isLast) 24.dp else 0.dp, if (isLast) 24.dp else 0.dp)
    return padding(horizontal = margin).clip(shape).background(color).drawWithContent {
        drawContent()
        if (!isFirst) drawLine(line, Offset(inset.toPx(), 0f), Offset(size.width - 16.dp.toPx(), 0f), 0.5.dp.toPx())
    }
}

/** For text with several looks at the end of a group. */
@Composable
fun GroupFooter(text: AnnotatedString, modifier: Modifier = Modifier) =
    Text(text, modifier.padding(start = 32.dp, end = 32.dp, top = 0.dp, bottom = 22.dp), 13.sp, color = colors.ink3, lineSpacing = 2.5f)
