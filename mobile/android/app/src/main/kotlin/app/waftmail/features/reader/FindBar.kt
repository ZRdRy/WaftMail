package app.waftmail.features.reader

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.mail.MailBody
import app.waftmail.mail.MailScroll
import app.waftmail.stores.app
import app.waftmail.ui.BarIcon
import app.waftmail.ui.Field
import app.waftmail.ui.Icon
import app.waftmail.ui.Keys
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.OnBack
import app.waftmail.ui.RequestSoon
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.TextButton
import app.waftmail.ui.atBottomEdge
import app.waftmail.ui.colors
import app.waftmail.ui.floating
import app.waftmail.ui.str
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch

/** Looks for words in a conversation: in its subject, then in its unfolded messages. */
@Stable
class MailSearch {
    var words by mutableStateOf("")
        private set

    /** How many places the subject has, and each body. */
    private var counts by mutableStateOf(emptyList<Int>())

    /** The place shown now, counted over all of them. */
    var current by mutableIntStateOf(0)
        private set
    private var bodies = emptyList<MailBody>()
    val total: Int get() = counts.sum()

    suspend fun look(words: String, conversation: Conversation, scroll: MailScroll) {
        bodies = conversation.openBodies
        val counts = listOf(places(words, conversation.title).size) + bodies.map { it.find(words) }
        currentCoroutineContext().ensureActive()
        this.words = words
        this.counts = counts
        current = 0
        if (total > 0) show(scroll)
    }

    /** The subject with its places marked, in the colours they have in a mail. */
    fun marked(subject: String): AnnotatedString = buildAnnotatedString {
        append(subject)
        places(words, subject).forEachIndexed { number, place ->
            addStyle(SpanStyle(Color(0xff1c1400), background = if (number == current) Color(0xffff9f2e) else Color(0xffffe28a)), place.first, place.last + 1)
        }
    }

    suspend fun step(way: Int, scroll: MailScroll) {
        if (total == 0) return
        current = (current + way + total) % total
        show(scroll)
    }

    fun end() {
        val searched = bodies
        app.scope.launch { for (body in searched) body.find("") }
        words = ""
        bodies = emptyList()
        counts = emptyList()
    }

    private suspend fun show(scroll: MailScroll) {
        var rest = current - (counts.firstOrNull() ?: 0)
        if (rest < 0) scroll.state.animateScrollTo(0, Motion.standard())
        bodies.zip(counts.drop(1)).forEach { (body, count) ->
            body.goTo(rest.takeIf { it in 0 until count })?.let { (top, height) -> scroll.reveal(body, top, height) }
            rest -= count
        }
    }
}

/** Where these words are in a text, whatever the case and the width of their letters. */
internal fun places(words: String, text: String): List<IntRange> {
    if (words.isEmpty()) return emptyList()
    val wanted = narrow(words)
    val where = narrow(text)
    return generateSequence(where.indexOf(wanted, ignoreCase = true)) { where.indexOf(wanted, it + wanted.length, ignoreCase = true) }
        .takeWhile { it >= 0 }.map { it until it + wanted.length }.toList()
}

private fun narrow(text: String): String {
    if (text.none { it in '！'..'～' || it == '　' }) return text
    return String(CharArray(text.length) { at -> text[at].let { if (it in '！'..'～') it - 0xfee0 else if (it == '　') ' ' else it } })
}

/** The bar that looks for words in a conversation, in place of the reader's own bar. */
@Composable
fun FindBar(conversation: Conversation, search: MailSearch, scroll: MailScroll, modifier: Modifier = Modifier, close: () -> Unit) {
    val field = rememberTextFieldState()
    val focus = remember { FocusRequester() }
    val scope = rememberCoroutineScope()
    val query = field.text.trim().toString()
    fun step(way: Int) = scope.launch { search.step(way, scroll) }
    OnBack(act = close)
    focus.RequestSoon()
    OnScene("find") { field.setTextAndPlaceCursorAtEnd("灰度") }
    DisposableEffect(search) { onDispose(search::end) }
    // A page drawn anew has no marks yet.
    LaunchedEffect(query, conversation.openBodies.map { it.pages }) {
        // Every key counts, but not each needs its own search.
        delay(120)
        // One letter is in every message.
        if (query.toByteArray().size > 1) conversation.unfoldWith(query)
        // Those unfolded just now start this anew as soon as they are drawn.
        if (!conversation.openBodies.all { it.isDrawn || it.phase is MailBody.Phase.Failed }) delay(1_000)
        search.look(query, conversation, scroll)
    }
    val room = LocalRoom.current
    Row(
        modifier.padding(start = room.left + 12.dp, end = room.right + 12.dp).atBottomEdge().widthIn(max = 560.dp).floating(CircleShape).height(50.dp)
            .padding(start = 15.dp, end = 10.dp),
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        Icon(R.drawable.ic_search, size = 20.dp, tint = colors.ink3)
        Field(field, str(R.string.find_in_this_message), Modifier.weight(1f), 16.sp, keyboard = Keys.plain(ImeAction.Search), focus = focus) { step(1) }
        // Nothing is said about new words before they were looked for.
        if (query.isNotEmpty() && (search.total > 0 || search.words == query)) {
            Text(if (search.total > 0) "${search.current + 1}/${search.total}" else str(R.string.none), size = 14.sp, color = colors.ink3, hasEvenDigits = true, lines = 1)
        }
        Row {
            BarIcon(R.drawable.ic_keyboard_arrow_up, str(R.string.previous_match), width = 34.dp, isEnabled = search.total > 0) { step(-1) }
            BarIcon(R.drawable.ic_keyboard_arrow_down, str(R.string.next_match), width = 34.dp, isEnabled = search.total > 0) { step(1) }
        }
        TextButton(str(R.string.done), size = 16f, weight = Semibold, onClick = close)
    }
}
