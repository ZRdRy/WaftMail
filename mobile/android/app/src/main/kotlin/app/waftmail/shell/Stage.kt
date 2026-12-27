package app.waftmail.shell

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.SaveableStateHolder
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.PointerIcon
import androidx.compose.ui.input.pointer.pointerHoverIcon
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.layout.ParentDataModifier
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpRect
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import app.waftmail.R
import app.waftmail.stores.Route
import app.waftmail.stores.Router
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.SheetSize
import app.waftmail.stores.app
import app.waftmail.ui.AtOnce
import app.waftmail.ui.BetweenBars
import app.waftmail.ui.Finger
import app.waftmail.ui.Haptic
import app.waftmail.ui.LocalDeck
import app.waftmail.ui.LocalHasBack
import app.waftmail.ui.LocalOnSheet
import app.waftmail.ui.LocalPage
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.LocalUnderBars
import app.waftmail.ui.Motion
import app.waftmail.ui.Room
import app.waftmail.ui.SheetControl
import app.waftmail.ui.Slide
import app.waftmail.ui.colors
import app.waftmail.ui.feels
import app.waftmail.ui.ignoresTouch
import app.waftmail.ui.str
import kotlin.math.abs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first

/** Where in the window something stands. */
private enum class Side { Sidebar, Left, Right, Front }

/** What stands there. */
private sealed interface Show {
    /** Of the page it is. */
    val route: Route? get() = null

    /** For [LeadsScreenReader], if it was opened. */
    val name: Any? get() = null

    data object Mailboxes : Show
    data class Page(val step: Router.Step) : Show {
        override val route get() = step.route
        override val name get() = step
    }

    data class NothingOpen(val beside: Route?) : Show
    data class Sheet(val presented: Router.Presented) : Show {
        override val name get() = presented.key
    }
}

/** One page or sheet that is open. The [key] stays the same wherever it goes. */
private data class Part(
    val key: Any, val side: Side, val level: Int, val show: Show, val hasBack: Boolean = level > 0,
    /** Of a sheet: it is out of sight until the page that was opened from it is closed. */
    val isAway: Boolean = false,
) {
    val isSheet get() = side == Side.Front && show is Show.Sheet

    /** It covers the window: a sheet that is as large as that, or a page that was opened from a sheet. */
    val isWhole get() = side == Side.Front && !isAway && (show !is Show.Sheet || show.presented.sheet.isWhole)
}

/** Everything that is open, by where it stands, each from the lowest to the topmost. */
private fun parts(router: Router, plan: Plan): List<Part> = buildList {
    val waiting = router.waiting
    // The last page that was opened may stand alone, and still lead back to the sheet it was opened from.
    val leadsBack = router.stack.lastOrNull()?.key.takeIf { waiting.isNotEmpty() }
    // The mailboxes beside it show what was chosen from them, and lead anywhere else.
    fun Show.isPlace() = plan.sidebar != null && this is Show.Page && step.way == Router.Way.Place
    fun stand(side: Side, shows: List<Pair<Any, Show>>) =
        shows.forEachIndexed { level, (key, show) -> add(Part(key, side, level, show, key == leadsBack || level > 0 && !show.isPlace())) }

    fun List<Router.Entry>.shown() = map { it.key to if (it is Router.Step) Show.Page(it) else Show.Sheet(it as Router.Presented) }
    val mailboxes = listOf("mailboxes" to Show.Mailboxes)
    if (plan.sidebar != null) stand(Side.Sidebar, mailboxes)
    stand(Side.Left, (if (plan.sidebar == null) mailboxes else emptyList()) + router.left.shown())
    if (plan.right != null) {
        // What is read meanwhile stands on the left, and not here as well.
        val hasNothing = router.opened.isEmpty() && !router.isReadingOnLeft
        stand(Side.Right, (if (hasNothing) listOf("nothing" to Show.NothingOpen(router.lists.lastOrNull())) else emptyList()) + router.right.shown())
    }
    stand(Side.Front, router.front.shown())
    waiting.shown().forEachIndexed { level, (key, show) -> add(Part(key, Side.Front, level, show, isAway = true)) }
}

/** One of them on the stage, with its movements. */
@Stable
private class Actor(val key: Any, first: Part, out: Float, alpha: Float, scope: CoroutineScope) {
    var part by mutableStateOf(first)

    /** 0: it is in its place. 1: it is out of sight, to the right, or below if it is a sheet. */
    val out = Slide(out, scope)
    val alpha = Slide(alpha, scope)

    /** How far from its place it still is, after the window has changed its shape. */
    val shiftX = Slide(0f, scope)
    val shiftY = Slide(0f, scope)

    /** How far a sheet of medium height is pulled up, and what is left of a change of its height. */
    val grown = Slide(0f, scope)
    val catchUp = Slide(0f, scope)
    var isLeaving by mutableStateOf(false)

    /** Another page takes its place, and fades in over it. */
    var isReplaced = false

    /** How fast the finger was that let it go, in its own height or width a second. */
    var speed = 0f
    val sheet = (key as? String)?.let(::SheetControl)

    /** Of a sheet, in pixels, as it was laid out last, and the keyboard then. */
    var height = 0
    var keyboard = 0
    var growth = 0
    val isStill get() = out.value == 0f && alpha.value == 1f && shiftX.value == 0f && shiftY.value == 0f && !isLeaving

    /** It waits out of sight. */
    val isGone get() = part.isAway && out.value == 1f

    /** How much of its place is open on the left while it comes or goes, from 0 to 1. [width]: of its place, in pixels. */
    fun opening(width: Float) = (out.value + shiftX.value / width).coerceIn(0f, 1f)
}

@Stable
private class StageState(private val scope: CoroutineScope) {
    /** In the order they came. That they stay in it keeps their views where they are. */
    val actors = mutableStateListOf<Actor>()

    /** The page that was typed on last. The keyboard is its own: it lifts nothing on the page beside it. */
    var typing by mutableStateOf<Any?>(null)
    private var parts = emptyList<Part>()
    private var plan: Plan? = null

    /** Whose state may have been put by. */
    private var remembered = setOf<Any>()

    fun actor(key: Any) = actors.firstOrNull { it.key == key }

    /** What stands on something at the same place, whether it stays or is on its way out. */
    fun above(actor: Actor): Actor? = actors.filter { it.part.side == actor.part.side && isHigher(it, actor) }.minByOrNull(::height)

    private fun isHigher(one: Actor, other: Actor) = height(one) > height(other)
    fun height(actor: Actor): Float = actor.part.level + if (!actor.isLeaving) 0f else if (actor.isReplaced) -0.5f else 0.5f

    private fun isBehind(actor: Actor?, front: Actor) = front.part.side == Side.Front && (actor?.part?.side != Side.Front || isHigher(front, actor))

    /** Nobody sees it: something in front covers the window, or it waits out of sight. `null`: what belongs to the stage itself. */
    fun isHidden(actor: Actor?) = actor?.isGone == true || actors.any { it.part.isWhole && it.isStill && isBehind(actor, it) }

    /** How far it moves along with a page that comes in front of it, of the [width] of the window. */
    fun pushed(actor: Actor, width: Float): Float {
        val page = actors.filter { !it.part.isSheet && isBehind(actor, it) }.minByOrNull(::height) ?: return 0f
        return -PARALLAX * (1 - page.opening(width)) * width
    }

    private fun List<Part>.top(side: Side) = lastOrNull { it.side == side && !it.isAway }

    /** Something that covers the window is in front of it. */
    private fun List<Part>.covers(part: Part) = any { it.isWhole && (part.side != Side.Front || it.level > part.level) }

    /** Brings the stage to what is open now. Runs while it is composed, so that not one frame is wrong. */
    fun show(parts: List<Part>, plan: Plan, density: Density) {
        val before = this.parts
        val old = this.plan
        this.parts = parts
        this.plan = plan
        remembered += parts.map { it.key }
        val isReshaped = old != null && old.form != plan.form
        for (part in parts) {
            // Nobody sees something come or go behind what covers the window: it is there when that leaves.
            val isSeen = !before.covers(part)
            val actor = actor(part.key)
            if (actor == null) {
                if (part.isAway || parts.covers(part) || part.side != Side.Front && parts.top(part.side) != part) continue
                val lastTop = before.top(part.side)
                val isNew = old != null && isSeen && before.none { it.key == part.key }
                val slides = isNew && !isReshaped && (part.side == Side.Front || lastTop != null && parts.any { it.key == lastTop.key && it.side == part.side })
                val fades = isNew && !slides && (lastTop != null || isReshaped)
                enter(part, if (slides) 1f else 0f, if (fades) 0f else 1f)
                continue
            }
            if (actor.part.side != part.side || isReshaped) move(actor, old, plan, part, density)
            if (part.isAway != actor.part.isAway && (isReshaped || !isSeen)) actor.out.put(if (part.isAway) 1f else 0f)
            if (actor.isLeaving) {
                actor.isLeaving = false
                actor.isReplaced = false
                actor.out.go(0f)
            }
            actor.part = part
        }
        for (actor in actors.toList()) {
            val part = actor.part
            if (parts.any { it.key == actor.key } || actor.isLeaving) continue
            val wasSeen = !actor.isGone && !before.covers(part) && (part.side == Side.Front || before.top(part.side)?.key == actor.key)
            if (isReshaped || !wasSeen) {
                actors -= actor
                continue
            }
            actor.isLeaving = true
            // It leaves the page below it, or another one that has just come takes its place.
            actor.isReplaced = if (part.side != Side.Front) parts.top(part.side)?.let { actor(it.key) }?.alpha?.goal == 0f || parts.covers(part) && actor.out.value == 0f else false
        }
    }

    /** Of two that show the same page only one is there: they would share what it knows, down to how far it is scrolled. */
    private fun enter(part: Part, out: Float, alpha: Float) {
        actors.removeAll { it.part.show.route != null && it.part.show.route == part.show.route }
        actors += Actor(part.key, part, out, alpha, scope)
    }

    /** It goes from where it was to where it belongs now. */
    private fun move(actor: Actor, old: Plan?, plan: Plan, part: Part, density: Density) = with(density) {
        val from = old?.rect(actor.part) ?: return@with
        val to = plan.rect(part) ?: return@with
        val x = (from.left - to.left).toPx() + actor.shiftX.value
        val y = (from.top - to.top).toPx() + actor.shiftY.value
        if (x != 0f) actor.shiftX.put(x)
        if (y != 0f) actor.shiftY.put(y)
    }

    /** Starts what [show] has put in place, once the first frame of it is there. */
    fun play() {
        for (actor in actors) {
            if (actor.shiftX.value != 0f && !actor.shiftX.isMoving) actor.shiftX.go(0f)
            if (actor.shiftY.value != 0f && !actor.shiftY.isMoving) actor.shiftY.go(0f)
            val side = actor.part.side
            if (actor.isLeaving || actor.part.isAway) {
                if (!actor.isReplaced && actor.out.goal != 1f) actor.out.go(1f, actor.speed) { if (actor.isLeaving) actors -= actor }
                continue
            }
            if (actor.out.goal == 1f) actor.out.go(0f, spec = if (actor.part.isSheet) Motion.spring(0.42) else Motion.standard()) { if (actor.part.isWhole) drop { it.part.side != Side.Front } }
            if (actor.alpha.goal == 0f) actor.alpha.go(1f, spec = Motion.quick()) { drop { it.part.side == side } }
        }
    }

    /** What has taken the place of these is there. */
    private fun drop(which: (Actor) -> Boolean) = actors.removeAll { it.isLeaving && it.isReplaced && which(it) }

    /** It is kept ready: what can be seen, what going back would show, and every sheet, with what was begun on it. */
    private fun isReady(part: Part): Boolean {
        val top = parts.top(part.side)
        if (part.show is Show.Sheet || part == top) return true
        if (part.show.route != null && parts.any { it !== part && it.show.route == part.show.route }) return false
        if (part.side != Side.Front) return part.level >= checkNotNull(top).level - 1
        // Down to the second one that covers the window.
        val whole = parts.filter { it.isWhole }
        return part.level >= (whole.getOrNull(whole.size - 2)?.level ?: 0)
    }

    /**
     * Once nothing moves: what is below the topmost is made ready, for going back, and what lies further down
     * is put away. What a page kept in [holder] goes when it is not among the [open] ones any more.
     */
    fun tidy(holder: SaveableStateHolder, open: Set<Any>) {
        val ready = parts.filter(::isReady)
        actors.removeAll { actor -> ready.none { it.key == actor.key } }
        for (part in ready) if (actor(part.key) == null) actors += Actor(part.key, part, if (part.isAway) 1f else 0f, 1f, scope)
        for (key in remembered) if (key !in open) holder.removeState(key)
        remembered = open
    }

    /** What going back closes needs what is below it at once. */
    fun prepareBack(key: Any) {
        val part = parts.firstOrNull { it.key == key } ?: return
        val below = parts.firstOrNull { it.side == part.side && it.level == part.level - 1 } ?: return
        if (actor(below.key) == null) enter(below, 0f, 1f)
    }

    val isBusy get() = actors.any { it.out.isMoving || it.alpha.isMoving || it.shiftX.isMoving || it.shiftY.isMoving }
}

private fun Plan.rect(part: Part): DpRect? = when (part.side) {
    Side.Sidebar -> sidebar
    Side.Left -> left
    Side.Right -> right
    Side.Front -> if (part.isSheet) null else DpRect(0.dp, 0.dp, width, height)
}

/** What the system shows at the edges of the window. */
@Immutable
data class Edges(val left: Dp = 0.dp, val top: Dp = 0.dp, val right: Dp = 0.dp, val bottom: Dp = 0.dp)

/** Of that, what reaches into the part of the window where a page stands. */
private fun Plan.room(rect: DpRect, edges: Edges, keyboard: () -> Int) = Room(
    rect.width, rect.height, maxOf(0.dp, edges.left - rect.left), maxOf(0.dp, edges.top - rect.top), maxOf(0.dp, edges.right - (width - rect.right)),
    maxOf(0.dp, edges.bottom - (height - rect.bottom)), keyboard,
)

/** How the gesture for going back moves what it is about to close. */
@Stable
class BackMotion internal constructor(internal val drag: (Float) -> Unit, internal val end: (Boolean) -> Unit) {
    fun follow(progress: Float) = drag(progress)
    fun finish(goes: Boolean) = end(goes)
}

/**
 * Everything that is open, each page and sheet in its place. All of them are children of one layout,
 * for as long as they are open: when the window changes its shape they only move. So a letter stays
 * where it was read to, a message keeps its cursor, and a sheet can become a page.
 */
@Composable
fun Stage(router: Router, plan: Plan, edges: Edges, onListWidth: (Dp?) -> Unit, back: (BackMotion) -> Unit) {
    val scope = rememberCoroutineScope()
    val stage = remember { StageState(scope) }
    val density = LocalDensity.current
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val parts = parts(router, plan)
    AtOnce(parts, plan) { stage.show(parts, plan, density) }
    val tops = parts.filter { !it.isAway }.groupBy { it.side }.mapValues { it.value.last().key }
    SideEffect { stage.play() }
    // The keyboard leaves with the page it was for, and stays where that only gets another place. After keys
    // were used, losing the focus is not enough for it to go.
    LaunchedEffect(tops) {
        if (stage.typing in tops.values) return@LaunchedEffect
        if (!comesBack()) focus.clearFocus()
        keyboard?.hide()
    }
    val holder = rememberSaveableStateHolder()
    LaunchedEffect(parts, plan) {
        delay(450)
        snapshotFlow { stage.isBusy }.first { !it }
        stage.tidy(holder, parts.mapTo(HashSet()) { it.key } + router.stack.map { it.key })
    }
    val ime = WindowInsets.ime
    val motion = remember {
        fun leaving(): Actor? = router.stack.lastOrNull()?.let { stage.actor(it.key) }
        BackMotion(
            drag = { progress ->
                val actor = leaving() ?: return@BackMotion
                stage.prepareBack(actor.key)
                actor.out.put(progress * if (actor.part.isSheet) 0.12f else 0.42f)
            },
            end = { goes -> if (!goes) leaving()?.out?.go(0f) },
        )
    }
    SideEffect { back(motion) }
    Layout(
        content = {
            for (actor in stage.actors) key(actor.key) { Frame(actor, stage, plan, edges, holder) { ime.getBottom(density) } }
            if (plan.hasDivider) Divider(plan, onListWidth)
            if (plan.right != null && plan.sidebar == null) {
                CompositionLocalProvider(LocalRoom provides plan.room(plan.right, edges) { 0 }) {
                    Box(Child(Piece.Board).layer(null)) {
                        LocalDeck.current?.screen?.Show()
                        Pages.Board()
                    }
                }
            }
            Box(Child(Piece.Welcome).layer(null)) { Pages.Welcome() }
        },
        Modifier.fillMaxSize(),
    ) { children, constraints -> with(StageLayout(stage, plan, edges, ime.getBottom(this))) { arrange(children, constraints) } }
}

/** What lies on the stage: pages and sheets, the ground behind a sheet, and what belongs to the stage itself. */
private enum class Piece { Actor, Scrim, Divider, Board, Welcome }

private data class Child(val piece: Piece, val actor: Actor? = null) : ParentDataModifier {
    override fun Density.modifyParentData(parentData: Any?) = this@Child
}

private class StageLayout(val stage: StageState, val plan: Plan, val edges: Edges, val keyboard: Int) {
    fun MeasureScope.arrange(children: List<Measurable>, constraints: Constraints): MeasureResult {
        val width = constraints.maxWidth
        val height = constraints.maxHeight
        class Placed(val child: Child, val view: Placeable, val x: Int, val y: Int)

        fun page(child: Child, view: Measurable, rect: DpRect): Placed {
            val x = rect.left.roundToPx()
            val y = rect.top.roundToPx()
            // To the last pixel, whatever the numbers were rounded to.
            val right = if (rect.right >= plan.width) width else rect.right.roundToPx()
            val bottom = if (rect.bottom >= plan.height) height else rect.bottom.roundToPx()
            return Placed(child, view.measure(Constraints.fixed(maxOf(0, right - x), maxOf(0, bottom - y))), x, y)
        }

        val all = children.map { view ->
            val child = view.parentData as Child
            when (child.piece) {
                Piece.Welcome -> Placed(child, view.measure(constraints.copy(minWidth = 0, minHeight = 0)), 0, 0)
                Piece.Divider -> Placed(child, view.measure(Constraints.fixed(DIVIDER.roundToPx(), height)), (checkNotNull(plan.right).left - DIVIDER / 2).roundToPx(), 0)
                Piece.Board -> page(child, view, checkNotNull(plan.right))
                Piece.Scrim -> Placed(child, view.measure(Constraints.fixed(width, height)), 0, 0)
                Piece.Actor -> {
                    val actor = checkNotNull(child.actor)
                    if (actor.part.isSheet) {
                        val (placeable, x, y) = sheet(view, actor, height)
                        Placed(child, placeable, x, y)
                    } else {
                        // Its place is gone while it still fades out: it stays as large as the window.
                        page(child, view, plan.rect(actor.part) ?: DpRect(0.dp, 0.dp, plan.width, plan.height))
                    }
                }
            }
        }
        return layout(width, height) {
            for (placed in all) {
                val actor = placed.child.actor
                if (stage.isHidden(actor)) continue
                if (actor == null) {
                    // In front of the pages, but below the sheets.
                    placed.view.place(placed.x, placed.y, 50f + placed.child.piece.ordinal)
                    continue
                }
                if (actor.part.side == Side.Front) {
                    val isScrim = placed.child.piece == Piece.Scrim
                    if (isScrim && actor.part.isWhole && actor.isStill) continue
                    placed.view.placeWithLayer(placed.x, placed.y, 100f + 2 * stage.height(actor) + if (isScrim) 0f else 0.9f) {
                        translationX = stage.pushed(actor, width.toFloat())
                        when {
                            isScrim -> if (actor.part.isSheet) alpha = (1 - actor.out.value).coerceIn(0f, 1f)
                            actor.part.isSheet -> translationY = actor.out.value * (size.height + 40.dp.toPx()) + actor.catchUp.value
                            else -> translationX += size.width * actor.out.value + actor.shiftX.value
                        }
                    }
                    continue
                }
                // Only what can be seen is drawn: of the pages on each other, the topmost.
                if (stage.above(actor)?.isStill == true) continue
                val order = when (actor.part.side) {
                    Side.Left -> 0f
                    Side.Right -> 20f
                    else -> 40f
                }
                placed.view.placeWithLayer(placed.x, placed.y, order + stage.height(actor)) {
                    val above = stage.above(actor)
                    val below = if (above == null || above.alpha.value < 1f) 0f else -PARALLAX * (1 - above.opening(size.width))
                    translationX = size.width * (actor.out.value + below) + actor.shiftX.value + stage.pushed(actor, width.toFloat())
                    translationY = actor.shiftY.value
                    alpha = actor.alpha.value.coerceIn(0f, 1f)
                }
            }
        }
    }

    private fun Density.sheet(view: Measurable, actor: Actor, windowHeight: Int): Triple<Placeable, Int, Int> {
        val route = (actor.part.show as Show.Sheet).presented.sheet
        val size = Pages.size(route)
        val place = plan.place(size, route is SheetRoute.Compose, edges.top, edges.bottom)
        val margin = if (size == SheetSize.Large || size == SheetSize.Full) 0 else place.margin.roundToPx()
        val top = place.top.roundToPx()
        val bottom = if (place.bottom >= plan.height) windowHeight else place.bottom.roundToPx()
        // Beside the keyboard, one that is not as high as the window stands on it.
        val lifted = if (size == SheetSize.Large || size == SheetSize.Full) bottom else minOf(bottom, windowHeight - keyboard)
        val width = (place.width.roundToPx() - 2 * margin).coerceAtLeast(0)
        val most = (lifted - margin - top).coerceAtLeast(0)
        val constraints = when (size) {
            SheetSize.Fitted -> Constraints(width, width, 0, most)
            SheetSize.Large, SheetSize.Full -> Constraints.fixed(width, most)
            SheetSize.Medium -> {
                val least = minOf(most, maxOf((most * 0.68f).toInt(), 420.dp.roundToPx()))
                actor.growth = most - least
                Constraints.fixed(width, least + ((most - least) * actor.grown.value).toInt())
            }
        }
        val placeable = view.measure(constraints)
        if (actor.height != 0 && size == SheetSize.Fitted && placeable.height != actor.height && keyboard == actor.keyboard && !actor.out.isMoving) {
            // Its content has changed: the upper edge glides to where it is now.
            val change = (placeable.height - actor.height).toFloat()
            actor.catchUp.put(actor.catchUp.value + change * if (place.isCard) 0.5f else 1f)
        }
        actor.height = placeable.height
        actor.keyboard = keyboard
        val y = if (place.isCard) top + (most - placeable.height) / 2 else lifted - margin - placeable.height
        return Triple(placeable, place.left.roundToPx() + margin, y)
    }
}

/** How far the page below moves along, of its width. */
private const val PARALLAX = 0.28f
private val DIVIDER = 24.dp

/** One page or sheet with everything around it. The views in it are the same whichever it is. */
@Composable
private fun Frame(actor: Actor, stage: StageState, plan: Plan, edges: Edges, holder: SaveableStateHolder, keyboard: () -> Int) {
    val part = actor.part
    val isSheet = part.isSheet
    val route = (part.show as? Show.Sheet)?.presented?.sheet
    val size = route?.let(Pages::size) ?: SheetSize.Full
    val density = LocalDensity.current
    val windowHeight = plan.height
    val rect: DpRect
    val room: Room
    if (isSheet) {
        val isFull = size == SheetSize.Full
        val place = plan.place(size, route is SheetRoute.Compose, edges.top, edges.bottom)
        rect = DpRect(place.left, place.top, place.left + place.width, place.bottom)
        val stands = place.bottom >= windowHeight
        room = remember(rect, edges, isFull, size, plan.fold) {
            Room(
                rect.width, rect.height, if (isFull) edges.left else 0.dp, if (isFull) edges.top else 0.dp, if (isFull) edges.right else 0.dp,
                if (!stands) 0.dp else if (size == SheetSize.Large || isFull) edges.bottom else maxOf(0.dp, edges.bottom - place.margin),
                // One that stands on the keyboard is not covered by it.
                if (size == SheetSize.Large || isFull) ({ covered(keyboard(), windowHeight - rect.bottom, density) }) else ({ 0 }),
                if (plan.form == Form.Laptop && route is SheetRoute.Compose) windowHeight - checkNotNull(plan.fold).start else 0.dp,
            )
        }
        LaunchedEffect(actor) { snapshotFlow { actor.catchUp.value to actor.catchUp.isMoving }.collect { (left, moves) -> if (left != 0f && !moves) actor.catchUp.go(0f) } }
        fun close() {
            if (actor.sheet?.isHeld != true) actor.sheet?.close() else Haptic.warning()
        }
        val away = str(R.string.close)
        Box(
            Child(Piece.Scrim, actor).fillMaxSize().background(Color.Black.copy(alpha = if (isFull) 0f else if (colors.isDark) 0.5f else 0.28f))
                .pointerInput(actor) { detectTapGestures { close() } }
                // For a screen reader too, what is behind the sheet is out of reach.
                .semantics {
                    contentDescription = away
                    onClick { close(); true }
                },
        )
    } else {
        rect = plan.rect(part) ?: DpRect(0.dp, 0.dp, plan.width, plan.height)
        room = remember(rect, plan.width, windowHeight, edges) {
            plan.room(rect, edges) { if (stage.typing == actor.key) covered(keyboard(), windowHeight - rect.bottom, density) else 0 }
        }
        if (part.side == Side.Front) Box(Child(Piece.Scrim, actor).fillMaxSize().shade(actor))
    }
    val shape: Shape = when {
        !isSheet || size == SheetSize.Full -> RectangleShape
        size == SheetSize.Large && !plan.place(size, route is SheetRoute.Compose, edges.top, edges.bottom).isCard -> RoundedCornerShape(topStart = 34.dp, topEnd = 34.dp)
        else -> RoundedCornerShape(34.dp)
    }
    CompositionLocalProvider(
        LocalRoom provides room, LocalHasBack provides part.hasBack, LocalOnSheet provides (isSheet && size != SheetSize.Full),
        LocalPage provides (part.show as? Show.Page)?.step?.route, LocalSheet provides actor.sheet.takeIf { part.show is Show.Sheet },
        LocalUnderBars provides remember { FocusRequester() },
    ) {
        Box(
            Child(Piece.Actor, actor).then(if (isSheet) Modifier.sheetDrag(actor, size).clip(shape) else Modifier.pageEdge(actor, stage).rounded(actor))
                .onFocusChanged { if (it.hasFocus) stage.typing = actor.key }.layer(if (part.side == Side.Front) actor.key else null).ignoresTouch { actor.isLeaving }
                .background(if (isSheet && size != SheetSize.Full) colors.sheet else colors.paper)
                // Of pages side by side, a screen reader reads one after the other.
                .semantics { isTraversalGroup = true }.named(part.show.name)
                // Touches stay on it.
                .pointerInput(Unit) { detectTapGestures {} },
        ) {
            // The bars of a sheet stand beside what scrolls, those of a page lie over it.
            BetweenBars(if (isSheet) 0.dp else room.barBottom, if (isSheet) 0.dp else room.rise + 58.dp) {
                holder.SaveableStateProvider(actor.key) { Pages.Show(part.show) }
            }
            if (isSheet && size != SheetSize.Full) Grabber(Modifier.align(Alignment.TopCenter))
        }
    }
}

private fun covered(keyboard: Int, below: Dp, density: Density): Int = with(density) { maxOf(0, keyboard - below.roundToPx()) }

@Composable
private fun Pages.Show(show: Show) = when (show) {
    Show.Mailboxes -> Mailboxes()
    is Show.Page -> Page(show.step.route)
    is Show.NothingOpen -> NothingOpen(show.beside)
    is Show.Sheet -> Sheet(show.presented.sheet)
}

@Composable
private fun Grabber(modifier: Modifier) =
    Box(modifier.offset(y = 6.dp).size(36.dp, 4.5.dp).background(colors.ink4.copy(alpha = 0.7f), CircleShape))

/** What a page looks like while another one slides over it: moved along a little, a little darker, and with the shadow of that one. */
private fun Modifier.pageEdge(actor: Actor, stage: StageState) = drawWithContent {
    // In front, all that is behind a page has its shade.
    val above = stage.above(actor)?.takeIf { it.alpha.value >= 1f && actor.part.side != Side.Front }
    val out = above?.opening(size.width) ?: 1f
    if (above == null || out >= 1f) return@drawWithContent drawContent()
    val moved = PARALLAX * size.width * (1 - out)
    // In its own measure: where its place begins, and where the page above does.
    val edge = out * size.width + moved
    clipRect(left = moved) { this@drawWithContent.drawContent() }
    shade(out, edge)
}

/** The same for all that is behind a page in front of the others. */
private fun Modifier.shade(front: Actor) = drawBehind { shade(front.out.value, front.out.value * size.width) }

/** [out]: how far the page that covers this one is still away. Its [edge] throws a shadow. */
private fun DrawScope.shade(out: Float, edge: Float) {
    drawRect(Color.Black, alpha = 0.1f * (1 - out))
    val shadow = 22.dp.toPx()
    drawRect(Brush.horizontalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.12f)), edge - shadow, edge), Offset(edge - shadow, 0f), Size(shadow, size.height))
}

/** A page has the corners of the display while it is moved away. */
private fun Modifier.rounded(actor: Actor) = graphicsLayer {
    val out = actor.out.value
    clip = true
    shape = if (out > 0f) RoundedCornerShape(minOf(1f, out * 9) * 30.dp.toPx()) else RectangleShape
}

/** A sheet goes with the finger: down until it leaves, and up if it can be higher. */
@Composable
private fun Modifier.sheetDrag(actor: Actor, size: SheetSize): Modifier {
    if (size == SheetSize.Full) return this
    val drag = remember(actor) { SheetDrag(actor) }
    val state = rememberDraggableState { drag.by(it) }
    return feels(drag.finger).nestedScroll(drag).draggable(state, Orientation.Vertical, onDragStopped = { drag.end(it) })
}

private class SheetDrag(private val actor: Actor) : NestedScrollConnection {
    val finger = Finger()
    private val canGrow get() = actor.growth > 0

    /** Moves the sheet by [y], and returns how much of that it took. */
    fun by(y: Float): Float {
        val height = actor.height.toFloat().coerceAtLeast(1f)
        var left = y
        if (left < 0) {
            if (actor.out.value > 0) {
                val taken = maxOf(left, -actor.out.value * height)
                actor.out.put(actor.out.value + taken / height)
                left -= taken
            }
            if (left < 0 && canGrow && actor.grown.value < 1) {
                val taken = maxOf(left, -(1 - actor.grown.value) * actor.growth)
                actor.grown.put(actor.grown.value - taken / actor.growth)
                left -= taken
            }
        } else {
            if (canGrow && actor.grown.value > 0) {
                val taken = minOf(left, actor.grown.value * actor.growth)
                actor.grown.put(actor.grown.value - taken / actor.growth)
                left -= taken
            }
            if (left > 0) {
                // One that must stay only gives a little.
                actor.out.put(actor.out.value + left / height * if (actor.sheet?.isHeld == true) 0.18f else 1f)
                left = 0f
            }
        }
        return y - left
    }

    fun end(velocity: Float) {
        val height = actor.height.toFloat().coerceAtLeast(1f)
        if (actor.out.value > 0) {
            val goes = actor.sheet?.isHeld != true && (velocity > 900 || actor.out.value > 0.33f && velocity > -300)
            if (goes) {
                actor.speed = velocity / height
                actor.sheet?.close()
            }
            // Closing it may have become a question.
            if (app.router.presented.any { it.id == actor.key }) actor.out.go(0f, velocity / height, Motion.thrown())
        }
        if (canGrow && actor.grown.value > 0 && actor.grown.value < 1) {
            val grows = if (abs(velocity) > 600) velocity < 0 else actor.grown.value > 0.5f
            actor.grown.go(if (grows) 1f else 0f, -velocity / actor.growth)
        }
    }

    // What scrolls on it goes first when it can.
    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset =
        if (available.y < 0 && isDragged(source) && (actor.out.value > 0 || canGrow && actor.grown.value < 1)) Offset(0f, by(available.y)) else Offset.Zero

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset =
        if (available.y > 0 && isDragged(source)) Offset(0f, by(available.y)) else Offset.Zero

    private fun isDragged(source: NestedScrollSource) = source == NestedScrollSource.UserInput && finger.isMoving

    override suspend fun onPreFling(available: Velocity): Velocity {
        if (actor.out.value <= 0 && !(canGrow && actor.grown.value > 0 && actor.grown.value < 1)) return Velocity.Zero
        end(available.y)
        return available
    }
}

/** Between the lists and the letter. Moving it makes one wider and the other narrower. */
@Composable
private fun Divider(plan: Plan, onListWidth: (Dp?) -> Unit) {
    val density = LocalDensity.current
    var isHeld by remember { mutableStateOf(false) }
    val from = remember { floatArrayOf(0f) }
    val line = colors.hairline
    val grip = if (isHeld) colors.brand else colors.ink4.copy(alpha = 0.55f)
    val state = rememberDraggableState {
        from[0] += it
        onListWidth(with(density) { from[0].toDp() })
    }
    Box(Child(Piece.Divider).fillMaxSize().drawBehind { drawLine(line, Offset(size.width / 2, 0f), Offset(size.width / 2, size.height), 0.5.dp.toPx()) }, Alignment.Center) {
        Box(
            Modifier.size(DIVIDER, 72.dp).pointerHoverIcon(PointerIcon(android.view.PointerIcon.TYPE_HORIZONTAL_DOUBLE_ARROW))
                .pointerInput(Unit) { detectTapGestures(onDoubleTap = { onListWidth(null) }) }
                .draggable(state, Orientation.Horizontal, onDragStarted = {
                    isHeld = true
                    Haptic.tick()
                    from[0] = with(density) { plan.left.width.toPx() }
                }, onDragStopped = { isHeld = false }),
            Alignment.Center,
        ) { Box(Modifier.size(4.dp, if (isHeld) 44.dp else 34.dp).background(grip, CircleShape)) }
    }
}
