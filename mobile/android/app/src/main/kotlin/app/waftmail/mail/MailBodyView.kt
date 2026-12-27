package app.waftmail.mail

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.offset
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import app.waftmail.R
import app.waftmail.core.MessageDetail
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Selectable
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.colors
import app.waftmail.ui.isInFront
import app.waftmail.ui.str
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The body of a message, as tall as it needs to be. A letter stands on the page's own background, a
 * designed mail on a sheet of its own. [bleed]: how far that may reach into the margins at both sides;
 * [ground]: the colour behind.
 */
@Composable
fun MailBodyView(message: MessageDetail, modifier: Modifier = Modifier, bleed: Dp = 0.dp, ground: Color = colors.paper) =
    MailBodyView(remember(message.id, message.bodyVersion) { MailBody(message) }, modifier, bleed, ground)

/** With a [mail] that the page around it knows as well, to translate or search it. No key leads to one that [isHidden] by something else on the page. */
@Composable
fun MailBodyView(mail: MailBody, modifier: Modifier = Modifier, bleed: Dp = 0.dp, ground: Color = colors.paper, isHidden: Boolean = false) {
    LaunchedEffect(mail) { mail.load() }
    when (val phase = mail.phase) {
        MailBody.Phase.Loading -> Placeholder(mail.height, modifier)
        MailBody.Phase.Ready -> if (remember(mail) { MailWebView.isThere }) Stage(mail, modifier, bleed, ground, isHidden) else Selectable(modifier.fillMaxWidth()) {
            Text(mail.content.text, size = 17.sp, lineSpacing = 6f)
        }
        is MailBody.Phase.Failed -> Failure(phase.reason, mail, modifier)
    }
}

@Composable
private fun Stage(mail: MailBody, modifier: Modifier, bleed: Dp, ground: Color, isHidden: Boolean) {
    val isNight = colors.isDark
    val darkens = mail.isDarkened ?: app.settings.darkenMessages
    // What the reader's text size makes of the letters of a mail, which may be less for large ones.
    val scale = with(LocalDensity.current) { 17.sp.toPx() / 17.dp.toPx() }
    val page = MailPage(
        isDark = isNight, darkens = darkens, showsRemote = mail.showsPictures, opensQuotes = mail.content.isAllQuote, openQuotes = mail.openQuotes,
        isBeside = mail.isBeside, bleed = bleed.value.toDouble(), textSize = (scale * app.settings.textZoom * 100).roundToInt(),
    )
    val message = mail.message
    val actions = MailWebActions(
        open = { address, words, isBeside -> MailLinks.open(address, words, message, isBeside) },
        translate = { Sentence(it, message.id).present() },
        ask = if (app.aiEnabled) ({ app.router.present(SheetRoute.Ask(message.threadId, message.id, it)) }) else null,
    )
    val isInFront = isInFront && !isHidden
    val scroll = LocalMailScroll.current
    if (scroll != null) DisposableEffect(scroll, mail) { onDispose { scroll.mails.remove(mail) } }

    // What covers the page until it is drawn, and then fades. A web view that fades itself would need a
    // picture of all of it.
    val cover = remember { Animatable(1f) }
    val sheet = if (mail.isSheet && mail.isDrawn) if (isNight && darkens) Color(0xFF181818) else Color.White else null
    val line = colors.hairline
    // Counts the web views: the system may end the process behind one to get memory back.
    var life by remember { mutableIntStateOf(0) }
    Box(
        modifier.fillMaxWidth().reaching(bleed).onPlaced { scroll?.mails?.put(mail, it) }
            .asTall(maxOf(mail.height, if (mail.isDrawn) 1f else LEAST), mail)
            .onSheet({ sheet }, ground, line, cover::value),
    ) {
        key(life) {
            AndroidView(
                { context -> MailWebView.next(context) },
                Modifier.fillMaxSize(),
                onRelease = MailWebView::close,
            ) { web ->
                web.actions = actions
                web.onGone = { life += 1 }
                web.onChange = { scroll?.comeBack(mail) }
                web.isInFront = isInFront
                web.show(page, mail)
            }
        }
        val isReady = mail.web?.isReady == true
        LaunchedEffect(isReady) { if (isReady) cover.animateTo(0f, tween(180, easing = LinearEasing)) else cover.snapTo(1f) }
        if (!mail.isDrawn) Placeholder(LEAST, Modifier.reaching(-bleed))
    }
}

/** How tall a view may be next to the width of any page. */
internal const val TALLEST = 262_000

/** How tall a mail may be: thousands of screens. */
private const val MOST = 8_000_000

/**
 * As tall as that many points. The longest mails are taller than any view can be: there the view of the
 * [mail] stands where the reader is, and shows that part of it.
 */
private fun Modifier.asTall(height: Float, mail: MailBody? = null) = layout { content, constraints ->
    val whole = height.dp.roundToPx().coerceAtMost(MOST)
    val placed = content.measure(constraints.copy(minHeight = minOf(whole, TALLEST), maxHeight = minOf(whole, TALLEST)))
    layout(placed.width, whole) {
        val part = if (whole > TALLEST) partInView(-(coordinates?.positionInRoot()?.y ?: 0f), whole) else 0
        mail?.showPart(part)
        placed.place(0, part)
    }
}

/**
 * Where the part begins that a view shows to somebody who has [seen] that much of a mail. Away from the ends of
 * the mail the view stands still on the screen and only its page moves: a web view keeps what it has drawn then.
 */
internal fun partInView(seen: Float, whole: Int): Int = (seen.toInt() - TALLEST / 2).coerceIn(0, whole - TALLEST)

/** As wide as its place and [by] more at both sides. */
private fun Modifier.reaching(by: Dp) = layout { content, constraints ->
    val more = by.roundToPx()
    val placed = content.measure(constraints.offset(horizontal = 2 * more))
    layout(placed.width - 2 * more, placed.height) { placed.place(-more, 0) }
}

/**
 * Draws a mail on its sheet, if it has one. The corners are painted over in the colour behind rather than
 * cut off, which with a web view would take a picture of all of the mail in memory.
 */
private fun Modifier.onSheet(sheet: () -> Color?, ground: Color, line: Color, cover: () -> Float) = drawWithCache {
    val radius = 20.dp.toPx()
    val corner = Path().apply {
        lineTo(radius, 0f)
        arcTo(Rect(0f, 0f, 2 * radius, 2 * radius), 270f, -90f, false)
        close()
    }
    val hair = 0.5.dp.toPx()
    onDrawWithContent {
        val colour = sheet()
        if (colour != null) drawRect(colour)
        drawContent()
        if (colour != null) {
            for (x in SIDES) for (y in SIDES) scale(x, y) { drawPath(corner, ground) }
            drawRoundRect(line, Offset(hair / 2, hair / 2), Size(size.width - hair, size.height - hair), CornerRadius(radius), Stroke(hair))
        }
        val covered = cover()
        if (covered > 0f) drawRect(ground.copy(alpha = ground.alpha * covered))
    }
}

private val SIDES = floatArrayOf(1f, -1f)

@Composable
private fun Failure(reason: String, mail: MailBody, modifier: Modifier) {
    val scope = rememberCoroutineScope()
    Column(modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp)) {
        Text(if (app.isOffline) str(R.string.the_text_of_this_message_isnt) else reason, size = 15.sp, color = colors.ink2)
        TextButton(str(R.string.retry), size = 15f) { scope.launch { mail.load() } }
    }
    val isOffline = app.isOffline
    val before = remember { booleanArrayOf(isOffline) }
    LaunchedEffect(isOffline) {
        if (before[0] && !isOffline) mail.load()
        before[0] = isOffline
    }
}

private const val LEAST = 80f

/** Stands where a body will be. Most are there at once, so it shows only after a moment. */
@Composable
private fun Placeholder(height: Float, modifier: Modifier = Modifier) {
    val shown = remember { Animatable(0f) }
    LaunchedEffect(Unit) {
        delay(450)
        shown.animateTo(1f, tween(300))
    }
    Column(
        modifier.fillMaxWidth().asTall(maxOf(height, LEAST)).graphicsLayer { alpha = shown.value }.clearAndSetSemantics {},
        Arrangement.spacedBy(13.dp), Alignment.Start,
    ) {
        val wash = colors.wash
        for (share in listOf(1f, 0.94f, 0.6f)) Box(Modifier.fillMaxWidth(share * 0.86f).height(13.dp).drawBehind { drawRoundRect(wash, cornerRadius = CornerRadius(size.height / 2)) })
    }
}
