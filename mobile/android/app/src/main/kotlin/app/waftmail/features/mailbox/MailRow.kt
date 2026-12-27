package app.waftmail.features.mailbox

import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.system.Clipboard
import app.waftmail.ui.Avatar
import app.waftmail.ui.Chip
import app.waftmail.ui.CodeChip
import app.waftmail.ui.Icon
import app.waftmail.ui.Medium
import app.waftmail.ui.Motion
import app.waftmail.ui.Palette
import app.waftmail.ui.Semibold
import app.waftmail.ui.SwipeButtons
import app.waftmail.ui.Text
import app.waftmail.ui.TintedChip
import app.waftmail.ui.colors
import app.waftmail.ui.cssColor
import app.waftmail.ui.darkening
import app.waftmail.ui.displayName
import app.waftmail.ui.plural
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import app.waftmail.ui.swiped
import app.waftmail.ui.text

/** How the rows of a list are drawn; the same for all of them. */
@Immutable
data class RowLook(val isCompact: Boolean, val previewLines: Int) {
    /** Where the text of a row starts, and the line below it. */
    val inset get() = if (isCompact) LEADING else LEADING + 42.dp + 12.dp

    companion object {
        val LEADING = 28.dp

        /** How far the rows make room for the circles while they are picked. */
        val PICKING = 34.dp
    }
}

/** One conversation in a list, on the ground that lights up beneath a finger. */
@Composable
fun MailRow(line: ListLine.Mail, page: ListPage, look: RowLook, modifier: Modifier = Modifier) {
    val row = line.row
    val id = row.thread.id
    val place = remember { arrayOfNulls<LayoutCoordinates>(1) }
    val isPicking = page.isPicking
    val tint = colors.brand
    val hairline = colors.hairline
    val inset = look.inset
    val swiping = page.swiping
    // Pale while it is in the hand.
    val shown by animateFloatAsState(if (id in MailDrag.rows) 0.35f else 1f, Motion.quick())
    Box(
        modifier.fillMaxWidth().then(if (shown < 1f) Modifier.alpha(shown) else Modifier).drawBehind {
            if (page.isTinted(id)) drawRect(tint, alpha = 0.09f)
            if (!line.isLast) drawLine(hairline, Offset(inset.toPx(), size.height), Offset(size.width, size.height), 0.5.dp.toPx())
        }.onPlaced { place[0] = it },
    ) {
        val isSwiped = swiping.id == id
        if (isSwiped) SwipeButtons(swiping, Modifier.matchParentSize())
        Box(
            Modifier.then(if (isSwiped) Modifier.swiped(swiping) else Modifier)
                .combinedClickable(
                    null, darkening(),
                    onLongClick = if (isPicking) null else fun() {
                        place[0]?.takeIf { it.isAttached }?.let { page.lift(row, it.boundsInRoot()) }
                    },
                ) { if (page.isPicking) page.toggle(id) else page.open(row.thread) }
                .clearAndSetSemantics { describe(row, page) },
        ) {
            RowWords(row, page, look)
        }
    }
    if (page.menuRow == id) MenuOfRow(row, page) { place[0]?.takeIf { it.isAttached }?.boundsInRoot() }
}

private fun SemanticsPropertyReceiver.describe(row: RowModel, page: ListPage) {
    val thread = row.thread
    contentDescription = row.spoken
    role = Role.Button
    if (page.isPicking) {
        selected = thread.id in page.picked
        onClick { page.toggle(thread.id); true }
        return
    }
    onClick { page.open(thread); true }
    onLongClick(text(R.string.more)) { page.menuRow = thread.id; true }
    customActions = buildList {
        val code = (row.chips.firstOrNull() as? RowChip.Code)?.code
        if (code != null) add(CustomAccessibilityAction(text(R.string.copy_code)) { Clipboard.putCode(code); page.codeCopied(thread); true })
        for (button in page.swipes(thread, toRight = false) + page.swipes(thread, toRight = true)) {
            if (button.id != "more") add(CustomAccessibilityAction(button.title) { button.run(); true })
        }
        add(CustomAccessibilityAction(text(R.string.select)) { page.pick(thread.id); true })
    }
}

@Composable
private fun RowWords(row: RowModel, page: ListPage, look: RowLook) {
    val thread = row.thread
    val isPicking = page.isPicking
    // The words have their new place at once, and only glide there.
    val shift = if (isPicking) RowLook.PICKING else 0.dp
    if (isPicking) PickMark(thread.id, page, Modifier.padding(top = if (look.isCompact) 9.dp else 22.dp))
    val glide = Modifier.graphicsLayer { translationX = (page.picking.value - if (isPicking) 1 else 0) * RowLook.PICKING.toPx() }
    Row(
        Modifier.fillMaxWidth().padding(start = RowLook.LEADING + shift, end = 18.dp, top = if (look.isCompact) 10.dp else 12.dp, bottom = if (look.isCompact) 10.dp else 12.dp)
            .unreadDot(thread.isUnread, look).then(if (page.isGliding) glide else Modifier),
        Arrangement.spacedBy(12.dp),
    ) {
        if (!look.isCompact) {
            Box(if (isPicking) Modifier else Modifier.pressable(scale = 0.92f, corner = 21.dp) { page.pick(thread.id) }) {
                Avatar(row.person.displayName, row.person.email)
            }
        }
        Column(Modifier.weight(1f)) {
            FirstLine(row)
            if (look.isCompact) {
                OnlyLine(row)
            } else {
                Text(row.title, size = 15.sp, weight = if (thread.isUnread) Medium else FontWeight.Normal, lineSpacing = 1.5f, lines = 1)
                if (look.previewLines > 0 && row.preview.isNotEmpty()) {
                    Text(row.preview, size = 14.5.sp, color = colors.ink3, lineSpacing = 1.15f, lines = look.previewLines)
                }
                if (row.chips.isNotEmpty()) {
                    FlowRow(Modifier.padding(top = 7.dp), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                        for (chip in row.chips) RowChipView(chip) { page.codeCopied(thread) }
                    }
                }
            }
        }
    }
}

/** The dot of unread mail, which springs away once it is read. It stands before the words. */
@Composable
private fun Modifier.unreadDot(isUnread: Boolean, look: RowLook): Modifier {
    val shown by animateFloatAsState(if (isUnread) 1f else 0f, spring(0.62f, Spring.StiffnessMediumLow))
    val color = colors.brand
    val unit = LocalDensity.current.fontScale
    return drawWithContent {
        drawContent()
        if (shown <= 0f) return@drawWithContent
        val y = (if (look.isCompact) 21 * unit / 2 else 21.5f).dp.toPx()
        drawCircle(color, 4.5.dp.toPx() * shown, Offset((-13.5).dp.toPx(), y), shown.coerceIn(0f, 1f))
    }
}

/** The circle in front of a row while rows are picked. */
@Composable
private fun PickMark(id: String, page: ListPage, modifier: Modifier) {
    val isPicked = id in page.picked
    val on by animateFloatAsState(if (isPicked) 1f else 0f, Motion.quick())
    Box(modifier.padding(start = 14.dp).size(24.dp).graphicsLayer { alpha = page.picking.value.coerceIn(0f, 1f) }, Alignment.Center) {
        if (on < 1f) Icon(R.drawable.ic_circle, size = 24.dp, tint = colors.ink4)
        if (on > 0f) Icon(R.drawable.ic_check_circle_fill, Modifier.graphicsLayer { alpha = on; scaleX = 0.7f + 0.3f * on; scaleY = scaleX }, 25.dp, colors.brand)
    }
}

@Composable
private fun FirstLine(row: RowModel) {
    val thread = row.thread
    Row(Modifier.padding(bottom = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.weight(1f), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            Text(row.who, Modifier.weight(1f, false), 16.5.sp, if (thread.isUnread) Semibold else Medium, lineSpacing = -0.45f, lines = 1)
            if (row.count != null) Text(row.count.toString(), size = 12.sp, weight = Semibold, color = colors.ink3, hasEvenDigits = true)
            Marks(row, colors)
        }
        Text(
            row.time, Modifier.padding(start = 6.dp), 13.5.sp, if (thread.isUnread) Medium else FontWeight.Normal,
            if (thread.isUnread) colors.brandText else colors.ink3, hasEvenDigits = true, lines = 1,
        )
    }
}

@Composable
private fun Marks(row: RowModel, colors: Palette) {
    val thread = row.thread
    val risk = row.risk(colors)
    if (risk == null && !thread.isAnswered && !thread.isStarred) return
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
        if (risk != null) Icon(R.drawable.ic_gpp_maybe, size = 16.dp, tint = risk)
        if (thread.isAnswered) Icon(R.drawable.ic_reply, size = 16.dp, tint = colors.ink3)
        if (thread.isStarred) Icon(R.drawable.ic_star_fill, size = 16.dp, tint = colors.amber)
    }
}

/** The colour of what the mail code thinks of the sender, if that is worth a mark. */
private fun RowModel.risk(colors: Palette): Color? = when (thread.securityRisk) {
    "danger" -> colors.danger
    "caution" -> colors.amber
    else -> null
}

/** The compact row's subject and the words after it, on one line. */
@Composable
private fun OnlyLine(row: RowModel) {
    val ink = colors.ink
    val ink3 = colors.ink3
    val words = remember(row, ink) {
        buildAnnotatedString {
            withStyle(SpanStyle(ink)) { append(row.title) }
            withStyle(SpanStyle(ink3)) { append("  " + row.preview) }
        }
    }
    Text(words, size = 14.5.sp, lineSpacing = 1.15f, lines = 1)
}

@Composable
private fun RowChipView(chip: RowChip, onCopy: () -> Unit) = when (chip) {
    is RowChip.Code -> CodeChip(chip.code, onCopy)
    is RowChip.State -> TintedChip(
        str(chip.delivery.words), when (chip.delivery) {
            RowDetail.Delivery.Waiting -> colors.brand
            RowDetail.Delivery.Failed -> Color(0xffdc2626)
            RowDetail.Delivery.Uncertain -> Color(0xffd97706)
        }, icon = when (chip.delivery) {
            RowDetail.Delivery.Waiting -> R.drawable.ic_send
            RowDetail.Delivery.Failed -> R.drawable.ic_error
            RowDetail.Delivery.Uncertain -> R.drawable.ic_help
        },
    )
    is RowChip.Wake -> TintedChip(chip.time, Color(0xffd97706), icon = R.drawable.ic_schedule)
    RowChip.Files -> Chip(str(R.string.attachments_2), R.drawable.ic_attach_file)
    is RowChip.File -> Chip(chip.name, R.drawable.ic_attach_file)
    is RowChip.More -> Chip("+${chip.count}")
    is RowChip.Photos -> Chip(plural(R.plurals.photos, chip.count, chip.count), R.drawable.ic_image)
    is RowChip.Label -> TintedChip(chip.label.name, cssColor(chip.label.color) ?: colors.brand)
}

/** The heading of a day. */
@Composable
fun DayHeading(title: String, modifier: Modifier = Modifier) =
    Text(title, modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 14.dp, bottom = 5.dp).semantics { heading() }, 13.sp, Semibold, colors.ink2)
