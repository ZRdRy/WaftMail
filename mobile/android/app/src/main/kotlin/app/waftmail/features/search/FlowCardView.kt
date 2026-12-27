package app.waftmail.features.search

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.mailbox.name
import app.waftmail.mail.LocalMailScroll
import app.waftmail.mail.MailBodyView
import app.waftmail.mail.MailTranslation
import app.waftmail.mail.rememberMailScroll
import app.waftmail.stores.app
import app.waftmail.ui.Avatar
import app.waftmail.ui.BarIcon
import app.waftmail.ui.Bold
import app.waftmail.ui.Chip
import app.waftmail.ui.DateText
import app.waftmail.ui.Icon
import app.waftmail.ui.Medium
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.pressable
import app.waftmail.ui.shrinksToFit
import app.waftmail.ui.str
import app.waftmail.ui.title
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first

/**
 * A conversation on a card: who, when, what about, and its latest message to read right there. [depth]: how
 * many cards lie on it; only the top one shows what it says, those below are paper. [hasActions]: what else
 * can be done with the letter does not stand elsewhere.
 */
@Composable
fun FlowCardView(pile: FlowPile, card: FlowCard, depth: Int, size: FlowPlan.CardSize, hasActions: Boolean, open: () -> Unit) {
    val isTop = depth == 0
    val isLetter = size == FlowPlan.CardSize.Letter
    val isNote = size == FlowPlan.CardSize.Note
    val seen = animateFloatAsState(if (isTop) 1f else 0f, tween(250, easing = EaseOut))
    // Setting a letter up takes a moment that nothing may move in.
    var isAtRest by remember { mutableStateOf(false) }
    LaunchedEffect(isTop, depth <= 1) {
        if (isAtRest || depth > 1) return@LaunchedEffect
        if (!isTop) delay(500)
        snapshotFlow { pile.isCalm }.first { it }
        isAtRest = true
    }
    Box(Modifier.fillMaxSize().then(if (isNote && isTop) Modifier.pressable(scale = 1f, label = str(R.string.open), corner = 34.dp, onClick = open) else Modifier)) {
        if (depth <= 1) Column(
            Modifier.graphicsLayer { alpha = seen.value }.fillMaxSize()
                .padding(if (isLetter) PaddingValues(20.dp, 20.dp, 20.dp, 16.dp) else PaddingValues(16.dp, 14.dp, 16.dp, 12.dp)),
        ) {
            Header(pile, card, if (isLetter) 42.dp else 36.dp) {
                if (hasActions && size == FlowPlan.CardSize.Low) FlowActions(pile, card, isSlim = true, open = open)
            }
            Text(
                card.translation?.subject ?: card.thread.title, Modifier.padding(top = if (isLetter) 14.dp else 8.dp).semantics { heading() },
                if (isLetter) 22.sp else 19.sp, Bold, lineSpacing = 2f, lines = if (isLetter) 4 else 2,
            )
            if (card.thread.securityRisk == "danger") Danger(isNote)
            else if (isNote) Text(card.thread.snippet, Modifier.ifItsLineFits().padding(top = 5.dp), 15.sp, color = colors.ink2, lineSpacing = 2f)
            if (!isNote) Letter(card, isAtRest, isTop, Modifier.weight(1f).padding(top = if (isLetter) 10.dp else 6.dp))
            if (hasActions && isLetter) FlowActions(pile, card, isSlim = false, Modifier.fillMaxWidth().padding(top = 12.dp), open)
        }
        Stamps(card)
    }
}

@Composable
private fun Header(pile: FlowPile, card: FlowCard, avatar: Dp, actions: @Composable () -> Unit) {
    val sender = card.sender
    Row(verticalAlignment = Alignment.CenterVertically) {
        Avatar(sender.name, sender.email, size = avatar)
        Column(Modifier.weight(1f).padding(horizontal = 12.dp).semantics(mergeDescendants = true) {}, Arrangement.spacedBy(1.dp)) {
            Text(sender.displayName, size = 16.5.sp, weight = Bold, lines = 1)
            Text(whenAndWhere(card), size = 13.sp, color = colors.ink3, lines = 1)
        }
        // The symbols end where the text does.
        Row(Modifier.offset(x = 10.dp)) {
            actions()
            val isStarred = card.thread.isStarred
            BarIcon(
                if (isStarred) R.drawable.ic_star_fill else R.drawable.ic_star, str(R.string.star), width = 44.dp, iconSize = 23.dp,
                tint = if (isStarred) colors.amber else colors.ink3, isOn = isStarred, onClick = pile::toggleStar,
            )
        }
    }
}

/** The time, and the mailbox when there are several. */
@Composable
private fun whenAndWhere(card: FlowCard): String {
    val date = DateText.full(card.message?.date ?: card.thread.lastDate)
    val account = app.account(card.thread.accountId).takeIf { app.accounts.size > 1 } ?: return date
    return "$date · ${app.name(account)}"
}

@Composable
private fun Danger(isBrief: Boolean) = Row(
    Modifier.padding(top = if (isBrief) 8.dp else 12.dp).fillMaxWidth().background(colors.dangerSoft, RoundedCornerShape(18.dp)).padding(horizontal = 14.dp, vertical = 11.dp)
        .semantics(mergeDescendants = true) {},
    Arrangement.spacedBy(11.dp),
) {
    Icon(R.drawable.ic_gpp_maybe, size = 22.dp, tint = colors.danger)
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(str(R.string.high_phishing_risk), size = 15.5.sp, weight = Semibold, color = colors.danger)
        if (!isBrief) Text(str(R.string.dont_open_links_or_enter_passwords_2), size = 14.sp, color = colors.ink2)
    }
}

@Composable
private fun Letter(card: FlowCard, isReady: Boolean, isTop: Boolean, modifier: Modifier) {
    val mails = rememberMailScroll(card.scroll)
    val paper = colors.card
    CompositionLocalProvider(LocalMailScroll provides mails) {
        Column(
            modifier.fillMaxWidth().drawWithContent {
                drawContent()
                drawRect(Brush.verticalGradient(listOf(paper.copy(alpha = 0f), paper), size.height - 34.dp.toPx(), size.height))
            }.verticalScroll(card.scroll).then(with(mails) { Modifier.scrolledMails() }).padding(bottom = 30.dp),
            Arrangement.spacedBy(12.dp),
        ) {
            val translation = card.translation
            if (translation == null || !isReady) return@Column
            val mail = translation.mail
            MailBodyView(mail, ground = paper, isHidden = !isTop)
            LaunchedEffect(translation, mail.phase) { translation.look() }
            LaunchedEffect(translation, mail.pages) { translation.putBack() }
            val files = mail.message.attachments.filterNot { it.isInline }
            if (files.isNotEmpty()) FlowRow(Modifier, Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
                for (file in files) Chip(file.filename, R.drawable.ic_attach_file)
            }
        }
    }
}

/** What else can be done with a letter. [isSlim]: symbols only. */
@Composable
fun FlowActions(pile: FlowPile, card: FlowCard, isSlim: Boolean, modifier: Modifier = Modifier, open: () -> Unit) = Row(
    if (isSlim) modifier else modifier.shrinksToFit(), Arrangement.spacedBy(if (isSlim) 0.dp else 8.dp), Alignment.CenterVertically,
) {
    val translation = card.translation
    if (translation?.language != null) {
        val title = when (translation.state) {
            MailTranslation.State.Original -> str(R.string.translate)
            MailTranslation.State.Working -> str(R.string.stop)
            is MailTranslation.State.Translated -> str(R.string.original_2)
        }
        Action(title, R.drawable.ic_translate, isSlim, pile::toggleTranslation)
    }
    if (card.canBeAnswered) Action(str(R.string.ai_reply), R.drawable.ic_auto_awesome, isSlim, pile::answer)
    if (!isSlim) Box(Modifier.weight(1f))
    Action(str(R.string.open), R.drawable.ic_open_in_full, isSlim, open)
}

/** With large letters there may not be room for even one line: better none than half of it. */
private fun Modifier.ifItsLineFits() = layout { text, constraints ->
    val placed = text.measure(constraints)
    val fits = constraints.maxHeight >= 26.sp.roundToPx()
    layout(placed.width, placed.height) { if (fits) placed.place(0, 0) }
}

@Composable
private fun Action(title: String, @DrawableRes icon: Int, isSlim: Boolean, onClick: () -> Unit) {
    if (isSlim) return BarIcon(icon, title, width = 40.dp, iconSize = 20.dp, tint = colors.brand, onClick = onClick)
    Row(
        Modifier.pressable(corner = 19.dp, onClick = onClick).background(colors.wash, CircleShape).heightIn(min = 38.dp).padding(horizontal = 14.dp),
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        Icon(icon, size = 17.dp, tint = colors.brand)
        Text(title, size = 14.5.sp, weight = Medium, lines = 1)
    }
}
