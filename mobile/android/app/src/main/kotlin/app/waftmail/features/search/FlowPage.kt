package app.waftmail.features.search

import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.layoutId
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.width
import androidx.compose.ui.zIndex
import app.waftmail.R
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.ThreadRef
import app.waftmail.stores.app
import app.waftmail.stores.sender
import app.waftmail.ui.Bold
import app.waftmail.ui.Deed
import app.waftmail.ui.Deeds
import app.waftmail.ui.Drift
import app.waftmail.ui.Envelope
import app.waftmail.ui.Fold
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalFolds
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.Medium
import app.waftmail.ui.Motion
import app.waftmail.ui.Room
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Semibold
import app.waftmail.ui.Shortcut
import app.waftmail.ui.Text
import app.waftmail.ui.breeze
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.floating
import app.waftmail.ui.holdsNotes
import app.waftmail.ui.listed
import app.waftmail.ui.outOfReach
import app.waftmail.ui.plural
import app.waftmail.ui.pressable
import app.waftmail.ui.scrollKeys
import app.waftmail.ui.shrinksToFit
import app.waftmail.ui.str
import app.waftmail.ui.text
import app.waftmail.ui.title
import kotlinx.coroutines.launch

/**
 * 逐封处理: the unread mail of the inbox one conversation at a time. Right is done, left is later, and the
 * buttons do the same. Where the cards and the buttons lie depends on the window; what can be done with them
 * does not.
 */
@Composable
fun FlowPage() {
    val pile = remember { app.router.memory(SheetRoute.Flow) { FlowPile() } }
    val room = LocalRoom.current
    val folds = LocalFolds.current
    val plan = remember(room, folds) {
        fun Fold.within(start: Dp) = copy(start = this.start - start, end = end - start)
        flowPlan(room.width - room.left - room.right, room.height - room.top - room.bottom, folds.map { it.within(if (it.isUpright) room.left else room.top) }, room.top)
    }
    // How far a card goes to be out of sight.
    pile.room = with(LocalDensity.current) { Size(room.width.toPx(), (room.height + 60.dp).toPx()) }
    var tries by remember { mutableIntStateOf(0) }
    LaunchedEffect(app.mailRevision, tries) { pile.update() }
    Keys(pile)

    val top = pile.top
    val sheet = LocalSheet.current
    fun open(card: FlowCard) = app.router.push(Route.Letter(ThreadRef(card.id, order = pile.queue.map { it.id })))
    Box(Modifier.fillMaxSize().flowSky(plan, room, pile.isFinished)) {
        FlowLayout(plan, pile.isFinished, Modifier.padding(room.left, room.top, room.right, room.bottom).fillMaxSize()) {
            RoundButton(R.drawable.ic_close, str(R.string.close), Modifier.layoutId(FlowPart.Close)) { sheet?.close() }
            Progress(pile, Modifier.layoutId(FlowPart.Progress))
            RoundButton(R.drawable.ic_undo, str(R.string.undo), Modifier.layoutId(FlowPart.Undo), isEnabled = pile.done.isNotEmpty(), onClick = pile::stepBack)
            Deck(pile, plan, Modifier.layoutId(FlowPart.Cards), { tries += 1 }, ::open)
            Buttons(pile, plan, Modifier.layoutId(FlowPart.Buttons))
            if (plan.shape == FlowPlan.Shape.Pages) {
                val isEmpty = pile.isFinished && pile.done.isEmpty()
                Box(Modifier.layoutId(FlowPart.Heading).alpha(if (pile.isLoaded && !isEmpty) 1f else 0f), Alignment.CenterStart) {
                    Text(if (pile.isFinished) str(R.string.just_handled) else str(R.string.up_next), Modifier.semantics { heading() }, 16.sp, Bold, lines = 1)
                }
                FlowNext(pile, Modifier.layoutId(FlowPart.Next).holdsNotes())
            }
            if (plan.shape == FlowPlan.Shape.Laptop && top != null) FlowPad(pile, top, Modifier.layoutId(FlowPart.Pad).holdsNotes()) { open(top) }
        }
    }
}

@Composable
private fun Keys(pile: FlowPile) {
    val scope = rememberCoroutineScope()
    val deeds = mapOf(
        Shortcut.Archive to Deed(text(R.string.done)) { pile.finish(FlowOutcome.Archive) }, Shortcut.Snooze to Deed(text(R.string.later)) { pile.finish(FlowOutcome.Snooze) },
        Shortcut.Trash to Deed(text(R.string.delete)) { pile.finish(FlowOutcome.Trash) }, Shortcut.Reply to Deed(text(R.string.reply), pile::reply),
        Shortcut.AiReply to Deed(text(R.string.ai_reply), pile::answer), Shortcut.Star to Deed(text(R.string.star), pile::toggleStar),
        Shortcut.Translate to Deed(text(R.string.translate), pile::toggleTranslation),
    )
    Deeds.Offer(deeds + pile.top?.let { scrollKeys(it.scroll, scope) }.orEmpty())
}

// Header

/** How much is left. Whoever cannot see the cards hears which one is on top now. */
@Composable
private fun Progress(pile: FlowPile, modifier: Modifier) {
    val left = if (pile.isFinished) str(R.string.all_done) else plural(R.plurals.left, pile.remaining, pile.remaining)
    val said = listOfNotNull(left, pile.top?.sender?.displayName, pile.top?.thread?.title).joinToString(", ")
    val part = animateFloatAsState(pile.progress, tween(500, easing = EaseOut))
    val ink = colors.ink
    val brand = colors.brand
    Column(
        modifier.clearAndSetSemantics {
            contentDescription = said
            liveRegion = LiveRegionMode.Polite
        }, Arrangement.spacedBy(7.dp), Alignment.CenterHorizontally,
    ) {
        AnimatedContent(
            left, Modifier.alpha(if (pile.isLoaded) 1f else 0f),
            { (fadeIn(Motion.quick()) + slideInVertically { it / 2 }) togetherWith (fadeOut(Motion.quick()) + slideOutVertically { -it / 2 }) using null }, Alignment.Center,
        ) { Text(it, size = 16.sp, weight = Bold, hasEvenDigits = true, lines = 1) }
        Box(Modifier.padding(horizontal = 22.dp).fillMaxWidth().height(4.dp).drawBehind {
            val round = CornerRadius(size.height / 2)
            drawRoundRect(ink, cornerRadius = round, alpha = 0.11f)
            if (part.value > 0f) drawRoundRect(brand, size = Size(maxOf(size.height, size.width * part.value), size.height), cornerRadius = round)
        })
    }
}

// Cards

@Composable
private fun Deck(pile: FlowPile, plan: FlowPlan, modifier: Modifier, onRetry: () -> Unit, open: (FlowCard) -> Unit) {
    Box(modifier.holdsNotes(plan.shape == FlowPlan.Shape.Side).throwsCards(pile), Alignment.Center) {
        val failure = pile.failure
        if (pile.isFinished) Ending(pile, plan.isLow || plan.shape == FlowPlan.Shape.Laptop)
        else if (pile.queue.isEmpty() && failure != null) FailedLoad(str(R.string.couldnt_load_mail), failure, onRetry)
        for (card in pile.drawn) key(card.id) {
            val depth = maxOf(0, pile.queue.indexOf(card))
            val isTop = card === pile.top
            val done = str(R.string.done)
            val later = str(R.string.later)
            Box(
                Modifier.zIndex(if (card.outcome == null) -depth.toFloat() else 1f).thrown(card, depth).then(
                    if (!isTop) Modifier.outOfReach() else Modifier.semantics {
                        customActions = listOf(
                            CustomAccessibilityAction(done) { pile.finish(FlowOutcome.Archive); true }, CustomAccessibilityAction(later) { pile.finish(FlowOutcome.Snooze); true },
                        )
                    },
                ),
            ) {
                // On a table what else can be done lies below the fold, with everything else for the hand.
                FlowCardView(pile, card, depth, plan.card, plan.shape != FlowPlan.Shape.Laptop) { open(card) }
            }
        }
    }
}

@Composable
private fun Ending(pile: FlowPile, isSmall: Boolean) {
    val sheet = LocalSheet.current
    val shown = remember { Animatable(0f) }
    LaunchedEffect(shown) { shown.animateTo(1f, tween(600, easing = EaseOut)) }
    val done = pile.count(FlowOutcome.Archive)
    val later = pile.count(FlowOutcome.Snooze)
    val gone = pile.count(FlowOutcome.Trash)
    val parts = listOfNotNull(
        if (done > 0) plural(R.plurals.done_3, done, done) else null, if (later > 0) plural(R.plurals.snoozed, later, later) else null, if (gone > 0) plural(R.plurals.deleted, gone, gone) else null,
    )
    BelowPicture(
        { Envelope(width = if (isSmall) 84.dp else 150.dp, drift = Drift.Floating) },
        Modifier.graphicsLayer {
            alpha = shown.value
            translationY = 24.dp.toPx() * (1 - shown.value)
        },
    ) {
        Text(str(R.string.all_caught_up_2), Modifier.padding(top = if (isSmall) 12.dp else 26.dp).semantics { heading() }, if (isSmall) 20.sp else 26.sp, Bold, align = TextAlign.Center, isBalanced = true)
        val nothing = if (pile.includesRead) str(R.string.no_mail_waiting_in_the_inbox) else str(R.string.no_unread_mail_in_the_inbox)
        Text(
            if (parts.isEmpty()) nothing else parts.listed, Modifier.padding(top = 6.dp), 16.sp, color = colors.ink2, lineSpacing = 2f,
            align = TextAlign.Center, isBalanced = true,
        )
        // Beside each other where there is little height.
        FlowRow(
            Modifier.padding(top = if (isSmall) 14.dp else 30.dp), Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally), Arrangement.spacedBy(12.dp),
            maxItemsInEachRow = if (isSmall) 2 else 1,
        ) {
            Way(str(R.string.back_to_inbox), isSmall) { sheet?.close() }
            if (pile.hasRead) Way(str(R.string.go_on_with_read_mail), isSmall) { app.scope.launch { pile.goOn() } }
        }
    }
}

/** Words and buttons in the middle below a [picture], which makes way for them where there is little height. If that is still not enough, they scroll. */
@Composable
private fun BelowPicture(picture: @Composable () -> Unit, modifier: Modifier, words: @Composable ColumnScope.() -> Unit) = Layout(
    {
        picture()
        Column(Modifier.padding(horizontal = 24.dp), horizontalAlignment = Alignment.CenterHorizontally, content = words)
    },
    modifier.fillMaxSize().verticalScroll(rememberScrollState()),
) { views, constraints ->
    val all = views.map { it.measure(constraints.copy(minWidth = 0, minHeight = 0)) }
    val parts = if (all.sumOf { it.height } <= constraints.minHeight) all else all.drop(1)
    val height = parts.sumOf { it.height }
    layout(constraints.maxWidth, maxOf(height, constraints.minHeight)) {
        var y = maxOf(0, constraints.minHeight - height) / 2
        for (part in parts) {
            part.place((constraints.maxWidth - part.width) / 2, y)
            y += part.height
        }
    }
}

/** Where to go on from the end. */
@Composable
private fun Way(title: String, isSmall: Boolean, onClick: () -> Unit) = Box(
    Modifier.pressable(corner = 25.dp, onClick = onClick).background(colors.card, CircleShape).heightIn(min = if (isSmall) 44.dp else 50.dp).padding(horizontal = 26.dp),
    Alignment.Center,
) { Text(title, weight = Semibold, color = colors.brandText, lines = 1) }

// Buttons

@Composable
private fun Buttons(pile: FlowPile, plan: FlowPlan, modifier: Modifier) {
    val isOver = pile.isFinished || pile.queue.isEmpty() && pile.failure != null
    val shown = animateFloatAsState(if (isOver) 0f else 1f, tween(300, easing = EaseOut))
    val bottom = LocalRoom.current.bottom
    val keys = plan.keys
    FlowKeys(
        keys,
        modifier.layout { view, constraints ->
            val placed = view.measure(constraints)
            // Once they are gone nothing can touch them.
            layout(placed.width, placed.height) { if (shown.value > 0f) placed.placeWithLayer(0, 0) { alpha = shown.value } }
        }.padding(bottom = maxOf(6.dp, 20.dp - bottom)),
    ) {
        val isEnabled = pile.top != null
        @Composable
        fun OutcomeKey(outcome: FlowOutcome) {
            // In a small window the card needs that room more.
            val place = outcome.place?.takeIf { plan.shape != FlowPlan.Shape.Cover }
            Key(str(outcome.title), outcome.icon, keys, isEnabled, outcome == FlowOutcome.Archive, place?.let { str(it) }) { pile.finish(outcome) }
        }
        OutcomeKey(FlowOutcome.Snooze)
        OutcomeKey(FlowOutcome.Trash)
        if (plan.shape != FlowPlan.Shape.Cover) Key(str(R.string.reply), R.drawable.ic_reply, keys, isEnabled, onClick = pile::reply)
        OutcomeKey(FlowOutcome.Archive)
    }
}

/** [place]: where the mail goes. */
@Composable
private fun Key(
    title: String, @DrawableRes icon: Int, keys: FlowPlan.Keys, isEnabled: Boolean, isProminent: Boolean = false, place: String? = null, onClick: () -> Unit,
) {
    val ink = if (isProminent) Color.White else colors.ink
    KeyColumn(
        Modifier.pressable(isEnabled, corner = 26.dp, onClick = onClick).floating(RoundedCornerShape(26.dp), if (isProminent) colors.brand else colors.raised)
            .heightIn(min = keys.height).padding(horizontal = 4.dp),
    ) {
        Icon(icon, size = keys.icon + 4.dp, tint = ink)
        Text(title, size = (keys.icon.value * 0.625f).sp, weight = Medium, color = ink, lines = 1)
        // It stands where the corners begin.
        if (place != null) Text(place, Modifier.padding(horizontal = 4.dp).shrinksToFit(), (keys.icon.value * 0.5f).sp, color = ink.copy(alpha = 0.72f), lines = 1, align = TextAlign.Center)
    }
}

/** What is on a button, below each other: a symbol, a word, and maybe a line close to that. In a low one the line is left out first, then the symbol. */
@Composable
private fun KeyColumn(modifier: Modifier, content: @Composable () -> Unit) = Layout(content, modifier) { views, constraints ->
    val gap = 3.dp.roundToPx()
    val all = views.map { it.measure(Constraints(maxWidth = constraints.maxWidth)) }
    fun height(parts: List<Placeable>) = parts.sumOf { it.height } + if (parts.size > 1) gap else 0
    // Three lines keep away from the edges.
    fun room(parts: List<Placeable>) = height(parts) + if (parts.size > 2) 8.dp.roundToPx() else 0
    val parts = listOf(all, all.take(2)).firstOrNull { room(it) <= constraints.maxHeight } ?: listOf(all[1])
    val width = constraints.constrainWidth(all.maxOf { it.width })
    val height = constraints.constrainHeight(room(parts))
    layout(width, height) {
        var y = (height - height(parts)) / 2
        for (part in parts) {
            part.place((width - part.width) / 2, y)
            y += part.height + if (part === parts[0]) gap else 0
        }
    }
}

// Around the cards

/** The sky over the whole window. Beside a list the wind would run through the words; there it comes up when all is done. */
@Composable
private fun Modifier.flowSky(plan: FlowPlan, room: Room, isFinished: Boolean): Modifier {
    val palette = colors
    val isBesideList = plan.shape == FlowPlan.Shape.Pages
    val wind = animateFloatAsState(if (isBesideList && !isFinished) 0f else 1f, tween(600, easing = EaseOut))
    return drawWithCache {
        val blue = Brush.verticalGradient(0f to palette.skyTop, 0.46f to palette.skyBottom, 0.86f to palette.skyBottom.copy(alpha = 0f))
        val width = if (isBesideList) (room.left + plan.cards.right).toPx() else size.width
        val strokes = breeze(width / 402, 240.dp.toPx() / 210)
        val line = Stroke(1.5.dp.toPx(), cap = StrokeCap.Round)
        onDrawBehind {
            drawRect(palette.group)
            drawRect(blue)
            if (wind.value > 0f) clipRect(right = width) { translate(top = 60.dp.toPx()) { drawPath(strokes, palette.breeze, wind.value, line) } }
        }
    }
}
