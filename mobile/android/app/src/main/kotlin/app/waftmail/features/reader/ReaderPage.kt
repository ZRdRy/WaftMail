package app.waftmail.features.reader

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.mail.LocalMailScroll
import app.waftmail.mail.MailTranslation
import app.waftmail.mail.rememberMailScroll
import app.waftmail.stores.Route
import app.waftmail.stores.ThreadRef
import app.waftmail.stores.app
import app.waftmail.stores.forward
import app.waftmail.stores.reply
import app.waftmail.ui.BarIcon
import app.waftmail.ui.BarTitle
import app.waftmail.ui.ButtonGroup
import app.waftmail.ui.Deed
import app.waftmail.ui.Deeds
import app.waftmail.ui.LocalDeck
import app.waftmail.ui.LocalFolds
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.PageBar
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Shortcut
import app.waftmail.ui.clearOfKeyboard
import app.waftmail.ui.colors
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.scrollKeys
import app.waftmail.ui.str
import app.waftmail.ui.text

/** Reading a conversation: its messages, and around them what can be done with it. */
@Composable
fun ReaderPage(ref: ThreadRef) {
    val scope = rememberCoroutineScope()
    val scroll = rememberScrollState()
    val reader = remember { Reader(ref, scroll, scope) }
    val conversation = reader.conversation
    val room = LocalRoom.current
    val mails = rememberMailScroll(scroll)
    Listening(ref, reader)
    val thread = conversation.summary
    // While it is being answered beside it, the answer is what counts.
    val isBesideAnswer = app.router.writing != null
    val deeds = if (conversation.phase == Conversation.Phase.Ready && thread != null) ReaderDeeds(reader, conversation, thread) else null
    val deck = LocalDeck.current
    // A display that folds is held at its sides: there the buttons stay at the bottom, where the thumbs are.
    val isWide = room.width >= 600.dp && LocalFolds.current.isEmpty()
    CompositionLocalProvider(LocalMailScroll provides mails) {
        Box(Modifier.scrollsWithArrows().fillMaxSize().background(colors.paper)) {
            val rise = with(LocalDensity.current) { 90.dp.toPx() }
            Box(
                Modifier.clearOfKeyboard().fillMaxSize().verticalScroll(scroll).then(with(mails) { Modifier.scrolledMails() })
                    .padding(start = room.left + 20.dp, end = room.right + 20.dp, top = room.barBottom + 4.dp, bottom = room.rise + if (isWide || deck != null) 30.dp else 78.dp)
                    .graphicsLayer {
                        val away = 1 - reader.arrival.value
                        translationY = rise * reader.direction * away
                        alpha = (1 - away).coerceIn(0f, 1f)
                    },
                Alignment.TopCenter,
            ) {
                ConversationView(reader, Modifier.widthIn(max = 800.dp).fillMaxWidth()) { reader.start(it) }
            }
            AnimatedContent(
                if (reader.isFinding) "find" else if (!isWide && deck == null && !isBesideAnswer && deeds != null) "deeds" else "",
                Modifier.align(Alignment.BottomCenter), { fadeIn(Motion.quick()) togetherWith fadeOut(Motion.quick()) }, Alignment.BottomCenter,
            ) { bar ->
                if (bar == "find") FindBar(reader.conversation, reader.search, mails) { reader.isFinding = false }
                if (bar == "deeds" && deeds != null) ReaderBar(deeds)
            }
            TopBar(reader, deeds.takeIf { isWide && deck == null && !isBesideAnswer })
        }
    }
    if (deeds != null && !isBesideAnswer) deck?.bar?.Take { ReaderDeck(deeds, reader) }
    if (deeds != null) Keys(reader, deeds, isBesideAnswer)
    OnScene("find") { reader.isFinding = true }
}

/** Keeps up with what is opened from the list, and with what happens to the conversation elsewhere. */
@Composable
private fun Listening(ref: ThreadRef, reader: Reader) {
    val conversation = reader.conversation
    val isReady = conversation.phase == Conversation.Phase.Ready
    LaunchedEffect(ref) { reader.turn(ref) }
    LaunchedEffect(conversation) { conversation.load() }
    LaunchedEffect(conversation, isReady) { if (isReady) reader.opened() }
    LaunchedEffect(conversation) {
        var seen = app.mailRevision
        snapshotFlow { app.mailRevision }.collect { now ->
            if (now == seen) return@collect
            val changed = app.changedThreads(seen)
            seen = now
            if (changed == null || conversation.id in changed) reader.refresh()
        }
    }
    val top = app.router.stack.lastOrNull()
    LaunchedEffect(top) { reader.watch(top) }
    // One that another page covers is there as well.
    val isInView = app.router.isInView(Route.Letter(ref))
    DisposableEffect(conversation.id, isInView) {
        if (isInView) app.router.reading = conversation.id
        onDispose { if (isInView && app.router.reading == conversation.id) app.router.reading = null }
    }
}

@Composable
private fun TopBar(reader: Reader, tools: ReaderDeeds?) {
    val conversation = reader.conversation
    val scroll = reader.scroll
    val under = with(LocalDensity.current) { 40.dp.toPx() }
    val hasTitle by remember(scroll, under) { derivedStateOf { scroll.value > under } }
    val isDark = colors.isDark
    val menu = rememberMenu {
        val thread = conversation.summary
        val latest = conversation.latest
        if (thread != null && latest != null) readerMenu(reader, thread, latest, isDark)
    }
    PageBar(
        { BarTitle(conversation.title, isShown = hasTitle && conversation.summary != null) }, scrolled = { scroll.value.toFloat() },
        trailing = {
            if (tools != null) ReaderTools(tools)
            ButtonGroup {
                BarIcon(R.drawable.ic_keyboard_arrow_up, str(R.string.previous_message), iconSize = 25.dp, isEnabled = reader.canStep(-1)) { reader.go(-1) }
                BarIcon(R.drawable.ic_keyboard_arrow_down, str(R.string.next_message), iconSize = 25.dp, isEnabled = reader.canStep(1)) { reader.go(1) }
            }
            RoundButton(R.drawable.ic_more_horiz, str(R.string.more), menu.anchor, isEnabled = conversation.phase == Conversation.Phase.Ready, onClick = menu::open)
        },
    )
}

/** Up and down scroll the letter, wherever on its page the focus is. The other keys go from button to button. */
private fun Modifier.scrollsWithArrows() = onPreviewKeyEvent { event ->
    val line = Shortcut.of(event.nativeKeyEvent)?.takeIf { it == Shortcut.LineDown || it == Shortcut.LineUp } ?: return@onPreviewKeyEvent false
    if (event.type == KeyEventType.KeyDown) Deeds.of(line)?.run()
    true
}

/** Gives the letter on show to the keys of a keyboard. */
@Composable
private fun Keys(reader: Reader, deeds: ReaderDeeds, isBesideAnswer: Boolean) {
    val scope = rememberCoroutineScope()
    Deeds.Offer(
        buildMap {
            if (!isBesideAnswer) putAll(letterKeys(reader, deeds))
            put(Shortcut.Find, Deed(text(R.string.find_in_message)) { reader.isFinding = true })
            putAll(scrollKeys(reader.scroll, scope))
            put(Shortcut.Page, Deed(text(R.string.next_page), reader::turnPage))
            if (reader.canStep(-1)) put(Shortcut.Previous, Deed(text(R.string.previous_message)) { reader.go(-1) })
            if (reader.canStep(1)) put(Shortcut.Next, Deed(text(R.string.next_message)) { reader.go(1) })
        },
    )
}

private fun letterKeys(reader: Reader, deeds: ReaderDeeds): Map<Shortcut, Deed> = buildMap {
    val conversation = reader.conversation
    val thread = conversation.summary ?: return@buildMap
    val latest = conversation.latest ?: return@buildMap
    if (!latest.isDraft) {
        put(Shortcut.Reply, Deed(text(R.string.reply)) { app.reply(latest) })
        put(Shortcut.ReplyAll, Deed(text(R.string.reply_all)) { app.reply(latest, all = true) })
        put(Shortcut.Forward, Deed(text(R.string.forward)) { app.forward(latest) })
    }
    val translation = conversation.translation(latest)
    if (translation.language != null) {
        put(
            Shortcut.Translate,
            if (translation.state == MailTranslation.State.Original) Deed(text(R.string.translate), translation::translate) else Deed(text(R.string.show_original), translation::showOriginal),
        )
    }
    for (deed in deeds.filing + listOfNotNull(deeds.ownMail, deeds.aiReply)) put(deed.shortcut, Deed(text(deed.name), deed.run))
    val all = listOf(thread)
    put(Shortcut.Unread, Deed(text(R.string.mark_as_unread)) { reader.leave { app.mail.setRead(all, false) } })
    put(Shortcut.Star, Deed(if (thread.isStarred) text(R.string.remove_star) else text(R.string.add_star)) { app.mail.setStarred(all, !thread.isStarred) })
    put(Shortcut.Spam, Deed(if (thread.isSpam) text(R.string.not_spam) else text(R.string.move_to_spam)) { reader.leave { if (thread.isSpam) app.mail.notSpam(all) else app.mail.spam(all) } })
}
