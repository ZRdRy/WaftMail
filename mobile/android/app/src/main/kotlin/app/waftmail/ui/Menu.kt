package app.waftmail.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R

/** What a menu offers. */
sealed interface MenuItem {
    data class Choice(
        val title: String, @param:DrawableRes val icon: Int?, val detail: String?, val isChecked: Boolean, val isDestructive: Boolean, val isEnabled: Boolean,
        /** Its colour, for a folder. */
        val dot: Color?,
        /** The menu stays, for something that is done step by step. */
        val staysOpen: Boolean, val run: () -> Unit,
    ) : MenuItem

    /** Opens further choices. */
    data class More(val title: String, @param:DrawableRes val icon: Int?, val items: List<MenuItem>) : MenuItem
    data class Heading(val title: String) : MenuItem

    /** Side by side, with their symbols above the names. */
    data class Side(val items: List<Choice>) : MenuItem
    data object Line : MenuItem
}

class MenuBuilder internal constructor() {
    internal val items = mutableListOf<MenuItem>()

    fun item(
        title: String, @DrawableRes icon: Int? = null, detail: String? = null, isChecked: Boolean = false, isDestructive: Boolean = false,
        isEnabled: Boolean = true, dot: Color? = null, staysOpen: Boolean = false, onClick: () -> Unit,
    ) {
        items += MenuItem.Choice(title, icon, detail, isChecked, isDestructive, isEnabled, dot, staysOpen, onClick)
    }

    fun more(title: String, @DrawableRes icon: Int? = null, build: MenuBuilder.() -> Unit) {
        items += MenuItem.More(title, icon, menuItems(build))
    }

    fun heading(title: String) {
        items += MenuItem.Heading(title)
    }

    /** The choices of [build] stand beside each other. */
    fun side(build: MenuBuilder.() -> Unit) {
        items += MenuItem.Side(menuItems(build).filterIsInstance<MenuItem.Choice>())
    }

    /** Between two groups; there is none at the ends, and never two. */
    fun line() {
        if (items.isNotEmpty() && items.last() != MenuItem.Line) items += MenuItem.Line
    }
}

fun menuItems(build: MenuBuilder.() -> Unit): List<MenuItem> = MenuBuilder().apply(build).items.dropLastWhile { it == MenuItem.Line }

/** Something that rises from the page with its menu below it. A tap on it does more: a letter opens. */
class Lifted(val width: Dp, val onClick: () -> Unit, val content: @Composable () -> Unit)

/** The menu that is open. It stands above everything, in the same window, so that the keyboard stays. */
class Menus {
    /** [items] are asked for again when something they say has changed. */
    class Open(val anchor: Rect, val width: Dp, val lifted: Lifted? = null, val content: (@Composable () -> Unit)? = null, val items: () -> List<MenuItem>)

    var open by mutableStateOf<Open?>(null)
        private set

    fun open(anchor: Rect, width: Dp = 252.dp, build: MenuBuilder.() -> Unit) {
        if (menuItems(build).isEmpty()) return
        Haptic.tick()
        open = Open(anchor, width) { menuItems(build) }
    }

    /** Raises a card from the place it stands for, with what can be done below it. */
    fun lift(anchor: Rect, card: Lifted, build: MenuBuilder.() -> Unit) {
        open = Open(anchor, 252.dp, card) { menuItems(build) }
    }

    /** The same place and look for something else, such as a short list to tick off. It stays until it is closed. */
    fun show(anchor: Rect, width: Dp, content: @Composable () -> Unit) {
        Haptic.tick()
        open = Open(anchor, width, content = content) { emptyList() }
    }

    fun close() {
        open = null
    }
}

val menus = Menus()

/** Where a menu opens: [anchor] goes on the button, whose click calls [open]. */
class MenuAnchor internal constructor(private val width: Dp, private val build: () -> MenuBuilder.() -> Unit) {
    private var place: LayoutCoordinates? = null
    val anchor: Modifier = Modifier.onPlaced { place = it }

    fun open() {
        val place = place?.takeIf { it.isAttached } ?: return
        menus.open(place.boundsInRoot(), width, build())
    }

    /** Opens something else there. */
    fun show(content: @Composable () -> Unit) {
        menus.show(place?.takeIf { it.isAttached }?.boundsInRoot() ?: return, width, content)
    }
}

/** [build] runs each time the menu opens. */
@Composable
fun rememberMenu(width: Dp = 252.dp, build: MenuBuilder.() -> Unit): MenuAnchor {
    val latest by rememberUpdatedState(build)
    return remember(width) { MenuAnchor(width) { latest } }
}

/**
 * Draws the menu that is open, at its button. [fold]: where the display is bent across, in pixels; what
 * is raised from a list then faces the reader, and its menu lies under the hand.
 */
@Composable
fun MenuLayer(fold: IntRange? = null) {
    val open = menus.open
    // It stays for a moment after it was closed, to leave.
    var shown by remember { mutableStateOf(open) }
    if (open != null) shown = open
    val menu = shown ?: return
    val grown = rememberSlide()
    LaunchedEffect(menu, open == null) {
        if (open != null) {
            grown.put(0f)
            grown.go(1f, spec = Motion.spring(if (menu.lifted == null) 0.3 else 0.36, 0.86f))
        } else {
            grown.go(0f, spec = Motion.spring(0.2)) { if (menus.open == null) shown = null }
        }
    }
    val safe = WindowInsets.safeDrawing
    val ime = WindowInsets.ime
    val outside = if (open != null) Modifier.pointerInput(menu) { detectTapGestures(onPress = { menus.close() }) } else Modifier
    val lifted = menu.lifted
    if (lifted != null) {
        val shade = colors.pick(0x52101a38, 0x99000000)
        LiftedMenu(menu, lifted, fold, { grown.value }, safe, Modifier.fillMaxSize().drawBehind { drawRect(shade, alpha = grown.value.coerceIn(0f, 1f)) }.then(outside))
        return
    }
    Box(Modifier.fillMaxSize().then(outside)) {
        var origin by remember { mutableStateOf(TransformOrigin(1f, 0f)) }
        val place = Modifier.layout { card, constraints ->
            val gap = 8.dp.roundToPx()
            val top = safe.getTop(this) + gap
            val bottom = constraints.maxHeight - maxOf(safe.getBottom(this), ime.getBottom(this)) - gap
            val width = minOf(menu.width.roundToPx(), constraints.maxWidth - 2 * gap)
            val below = bottom - (menu.anchor.bottom.toInt() + gap)
            val above = menu.anchor.top.toInt() - gap - top
            val placed = card.measure(Constraints(width, width, 0, maxOf(below, above, (bottom - top) / 2)))
            val opensDown = placed.height <= below || below >= above
            val isRight = menu.anchor.center.x > constraints.maxWidth / 2
            val x = (if (isRight) menu.anchor.right.toInt() - placed.width else menu.anchor.left.toInt()).coerceIn(gap, maxOf(gap, constraints.maxWidth - placed.width - gap))
            val y = (if (opensDown) menu.anchor.bottom.toInt() + gap else menu.anchor.top.toInt() - gap - placed.height).coerceIn(top, maxOf(top, bottom - placed.height))
            val pivot = TransformOrigin(((menu.anchor.center.x - x) / placed.width.coerceAtLeast(1)).coerceIn(0f, 1f), if (opensDown) 0f else 1f)
            if (origin != pivot) origin = pivot
            layout(constraints.maxWidth, constraints.maxHeight) { placed.place(x, y) }
        }.opening({ grown.value }) { origin }
        val content = menu.content
        if (content == null) MenuCard(menu.items, place, menus::close) else Box(place.menuCard()) { content() }
    }
}

@Composable
private fun Modifier.menuCard() = floating(RoundedCornerShape(26.dp), elevation = 18.dp).ignoresTouch { menus.open == null }.pointerInput(Unit) { detectTapGestures {} }

private fun Modifier.opening(grown: () -> Float, origin: () -> TransformOrigin) = graphicsLayer {
    val size = 0.55f + 0.45f * grown()
    scaleX = size
    scaleY = size
    alpha = (grown() * 1.6f).coerceIn(0f, 1f)
    transformOrigin = origin()
}

/** The raised card and its menu: one below the other, or side by side where the window is too low for that. */
@Composable
private fun LiftedMenu(menu: Menus.Open, lifted: Lifted, fold: IntRange?, grown: () -> Float, safe: WindowInsets, modifier: Modifier) {
    var pivot by remember { mutableStateOf(TransformOrigin(0f, 0f)) }
    Layout(
        content = {
            Box(
                Modifier.graphicsLayer {
                    val size = 0.92f + 0.08f * grown()
                    scaleX = size
                    scaleY = size
                    alpha = (grown() * 2f).coerceIn(0f, 1f)
                }.pressable(scale = 0.98f, corner = 26.dp) {
                    menus.close()
                    lifted.onClick()
                }.floating(RoundedCornerShape(26.dp), elevation = 18.dp),
            ) { lifted.content() }
            MenuCard(menu.items, Modifier.opening(grown) { pivot }, menus::close)
        },
        modifier,
    ) { (card, choices), constraints ->
        val gap = 10.dp.roundToPx()
        val top = safe.getTop(this) + gap
        val bottom = constraints.maxHeight - safe.getBottom(this) - gap
        val left = safe.getLeft(this, layoutDirection) + gap
        val right = constraints.maxWidth - safe.getRight(this, layoutDirection) - gap
        val width = minOf(lifted.width.roundToPx(), right - left)
        val beside = minOf(menu.width.roundToPx(), right - left)
        val x = (menu.anchor.center.x.toInt() - width / 2).coerceIn(left, right - width)
        if (fold != null) {
            val raised = card.measure(Constraints(width, width, 0, fold.first - top - gap))
            val list = choices.measure(Constraints(beside, beside, 0, bottom - fold.last - gap))
            val under = (menu.anchor.center.y.toInt() - list.height / 2).coerceIn(fold.last + gap, maxOf(fold.last + gap, bottom - list.height))
            return@Layout layout(constraints.maxWidth, constraints.maxHeight) {
                raised.place(x, top + (fold.first - gap - top - raised.height) / 2)
                list.place((menu.anchor.center.x.toInt() - beside / 2).coerceIn(left, right - beside), under)
            }
        }
        val list = choices.measure(Constraints(beside, beside, 0, bottom - top))
        val hasRoomBeside = width + gap + beside <= right - left
        val isSide = hasRoomBeside && bottom - top - gap - list.height < 150.dp.roundToPx()
        val raised = card.measure(Constraints(width, width, 0, if (isSide) bottom - top else maxOf(bottom - top - gap - list.height, 96.dp.roundToPx())))
        layout(constraints.maxWidth, constraints.maxHeight) {
            if (isSide) {
                val opensRight = x + width + gap + beside <= right
                val from = if (opensRight) x else minOf(x, right - width).coerceAtLeast(left + beside + gap)
                val y = (menu.anchor.top.toInt()).coerceIn(top, maxOf(top, bottom - maxOf(raised.height, list.height)))
                raised.place(from, y)
                list.place(if (opensRight) from + width + gap else from - gap - beside, y)
            } else {
                val high = raised.height + gap + list.height
                val y = menu.anchor.top.toInt().coerceIn(top, maxOf(top, bottom - high))
                raised.place(x, y)
                list.place(x, minOf(y + raised.height + gap, bottom - list.height))
            }
        }
    }
}

/** The card with the choices. */
@Composable
fun MenuCard(items: () -> List<MenuItem>, modifier: Modifier = Modifier, close: () -> Unit) {
    val now by remember(items) { derivedStateOf(items) }
    // The names of the choices that lead to where it is now.
    var opened by remember(items) { mutableStateOf(emptyList<String>()) }
    fun choose(choice: MenuItem.Choice) {
        if (!choice.staysOpen) close()
        choice.run()
    }
    val title = str(R.string.more)
    Box(modifier.semantics { paneTitle = title }.menuCard()) {
        AnimatedContent(opened, transitionSpec = {
            (fadeIn(Motion.quick()) togetherWith fadeOut(Motion.quick())) using SizeTransform { _, _ -> Motion.quick() }
        }) { path ->
            val level = path.fold(null as MenuItem.More?) { above, name -> (above?.items ?: now).firstOrNull { it is MenuItem.More && it.title == name } as? MenuItem.More }
            Column(Modifier.verticalScroll(rememberScrollState()).padding(vertical = 8.dp)) {
                if (level != null) {
                    MenuRow(level.title, R.drawable.ic_arrow_back, weight = Semibold) { opened = path.dropLast(1) }
                    MenuLine()
                }
                for (item in level?.items ?: now) when (item) {
                    is MenuItem.Choice -> MenuRow(item.title, item.icon, item.detail, item.isChecked, item.isDestructive, item.isEnabled, dot = item.dot) { choose(item) }
                    is MenuItem.More -> MenuRow(item.title, item.icon, opens = true) {
                        Haptic.tick()
                        opened = path + item.title
                    }
                    is MenuItem.Side -> Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp)) {
                        for (choice in item.items) SideChoice(choice, Modifier.weight(1f)) { choose(choice) }
                    }
                    is MenuItem.Heading -> Text(item.title, Modifier.padding(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 5.dp).semantics { heading() }, 13.sp, Medium, colors.ink3)
                    MenuItem.Line -> MenuLine()
                }
            }
        }
    }
}

@Composable
private fun SideChoice(choice: MenuItem.Choice, modifier: Modifier, onClick: () -> Unit) {
    Column(
        modifier.pressable(choice.isEnabled, 0.92f, onClick = onClick).alpha(if (choice.isEnabled) 1f else 0.4f).padding(vertical = 8.dp),
        Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally,
    ) {
        if (choice.icon != null) Icon(choice.icon, size = 23.dp)
        Text(choice.title, size = 13.sp, lines = 1)
    }
}

@Composable
private fun MenuLine() = Box(Modifier.padding(horizontal = 20.dp, vertical = 7.dp).fillMaxWidth().height(0.5.dp).background(colors.hairline))

@Composable
private fun MenuRow(
    title: String, @DrawableRes icon: Int?, detail: String? = null, isChecked: Boolean = false, isDestructive: Boolean = false, isEnabled: Boolean = true,
    opens: Boolean = false, weight: FontWeight = FontWeight.Normal, dot: Color? = null, onClick: () -> Unit,
) {
    val color: Color = if (isDestructive) colors.danger else colors.ink
    Row(
        Modifier.semantics { if (isChecked) selected = true }.tappable(isEnabled, role = Role.Button, onClick = onClick).alpha(if (isEnabled) 1f else 0.4f)
            .fillMaxWidth().heightIn(min = 44.dp).padding(horizontal = 20.dp, vertical = 7.dp),
        Arrangement.spacedBy(13.dp), Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, size = 21.dp, tint = color)
        if (dot != null) Box(Modifier.width(21.dp), Alignment.Center) { Box(Modifier.size(11.dp).background(dot, CircleShape)) }
        Column(Modifier.weight(1f)) {
            Text(title, size = 16.sp, weight = weight, color = color)
            if (detail != null) Text(detail, size = 13.sp, color = colors.ink3, lines = 1)
        }
        if (isChecked) Icon(R.drawable.ic_check, Modifier.width(20.dp), 20.dp, colors.brand)
        if (opens) Icon(R.drawable.ic_chevron_right, Modifier.width(20.dp), 20.dp, colors.ink4)
    }
}
