package app.waftmail.features.search

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.mailbox.name
import app.waftmail.ui.Avatar
import app.waftmail.ui.DateText
import app.waftmail.ui.Icon
import app.waftmail.ui.Medium
import app.waftmail.ui.Motion
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.icon
import app.waftmail.ui.plural
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import app.waftmail.ui.tint
import app.waftmail.ui.title

/**
 * The right page: what comes after the card on top. A tap takes one out of the pile and puts it there. At
 * the end it says what became of them all.
 */
@Composable
fun FlowNext(pile: FlowPile, modifier: Modifier = Modifier) = LazyColumn(modifier.fadingOut(28.dp), contentPadding = PaddingValues(bottom = 24.dp)) {
    if (pile.isFinished) {
        items(pile.done.asReversed(), { it.id }) { NextRow(it, it === pile.done.last(), Modifier.animateItem()) }
        return@LazyColumn
    }
    val following = pile.queue.drop(1)
    items(following, { it.id }) { card ->
        val moves = Modifier.animateItem(Motion.quick(), Motion.standard(), Motion.quick())
        NextRow(card, card === following.first(), moves.pressable(scale = 0.985f, label = str(R.string.moves_it_to_the_top), corner = 12.dp) { pile.bring(card) })
    }
    // Below the rows: those that are not read in yet, or that there are none.
    val more = pile.remaining - pile.queue.size
    if (more > 0) item("more") {
        LaunchedEffect(pile.queue.size) { pile.readOn() }
        Note(plural(R.plurals.more_2, more, more))
    } else if (following.isEmpty() && pile.top != null) item("last") { Note(str(R.string.this_is_the_last_one)) }
}

@Composable
private fun Note(text: String) = Box(Modifier.heightIn(min = 52.dp).padding(start = 6.dp), Alignment.CenterStart) { Text(text, size = 14.sp, color = colors.ink3) }

/** What scrolls out at the bottom fades, whatever is behind it. */
private fun Modifier.fadingOut(height: Dp) = graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
    drawContent()
    drawRect(Brush.verticalGradient(listOf(Color.Black, Color.Transparent), size.height - height.toPx(), size.height), blendMode = BlendMode.DstIn)
}

/** A conversation in one line and a half. One that was dealt with says how. */
@Composable
private fun NextRow(card: FlowCard, isFirst: Boolean, modifier: Modifier) {
    val sender = card.sender
    val outcome = card.outcome
    Row(modifier.lineAbove(isFirst, 56.dp).padding(horizontal = 6.dp, vertical = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Avatar(sender.name, sender.email, size = 38.dp)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
                val unread = str(R.string.unread_2)
                if (outcome == null && card.thread.isUnread) Box(Modifier.size(8.dp).background(colors.brand, CircleShape).semantics { contentDescription = unread })
                Text(sender.displayName, Modifier.weight(1f), 15.5.sp, Semibold, lines = 1)
                Text(DateText.short(card.thread.lastDate), size = 13.sp, color = colors.ink3, lines = 1)
            }
            Text(card.thread.title, size = 14.5.sp, color = colors.ink2, lines = 1)
        }
        if (outcome != null) Icon(outcome.icon, Modifier.padding(horizontal = 4.dp), 20.dp, outcome.tint, str(outcome.title))
    }
}

/**
 * The half that lies on the table: a finger that moves here moves the card above, or the letter on it, so
 * that no hand covers what is read.
 */
@Composable
fun FlowPad(pile: FlowPile, card: FlowCard, modifier: Modifier = Modifier, open: () -> Unit) {
    val shape = RoundedCornerShape(34.dp)
    Box(
        modifier.background(colors.card.copy(alpha = 0.5f), shape).border(0.5.dp, colors.hairline, shape)
            .throwsCards(pile).scrollable(card.scroll, Orientation.Vertical, reverseDirection = true),
    ) {
        val isStill by remember(card) { derivedStateOf { card.x.value == 0f } }
        val words = animateFloatAsState(if (isStill) 1f else 0.35f, tween(200, easing = EaseOut))
        // The card itself can be reached, and has the same actions.
        Row(Modifier.fillMaxSize().padding(horizontal = 26.dp).clearAndSetSemantics {}, verticalAlignment = Alignment.CenterVertically) {
            Sign(FlowOutcome.Snooze, R.drawable.ic_arrow_back) { -card.x.value }
            Text(
                str(R.string.swipe_sideways_to_sort_up_and), Modifier.weight(1f).padding(horizontal = 12.dp).graphicsLayer { alpha = words.value }, 14.sp, color = colors.ink3,
                align = TextAlign.Center, isBalanced = true,
            )
            Sign(FlowOutcome.Archive, R.drawable.ic_arrow_forward) { card.x.value }
        }
        FlowActions(pile, card, isSlim = false, Modifier.fillMaxWidth().padding(16.dp), open)
    }
}

/** What lies in a direction; it lights up while a card is on its way there. */
@Composable
private fun Sign(outcome: FlowOutcome, @DrawableRes icon: Int, pull: () -> Float) = Box(
    Modifier.graphicsLayer {
        scaleX = 1 + 0.12f * pulled(pull())
        scaleY = scaleX
    },
) {
    @Composable
    fun Words(tint: Color, modifier: Modifier) = Column(modifier, Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
        Icon(icon, size = 24.dp, tint = tint)
        Text(str(outcome.title), size = 13.sp, weight = Medium, color = tint, lines = 1)
    }
    Words(colors.ink3, Modifier.graphicsLayer { alpha = 1 - pulled(pull()) })
    Words(outcome.tint, Modifier.graphicsLayer { alpha = pulled(pull()) })
}
