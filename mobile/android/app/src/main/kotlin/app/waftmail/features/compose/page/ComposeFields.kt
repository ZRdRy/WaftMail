package app.waftmail.features.compose.page

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.keyframes
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import app.waftmail.R
import app.waftmail.features.compose.message.ComposeFailure
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.message.ComposeModel.Kind
import app.waftmail.features.compose.message.canSend
import app.waftmail.features.compose.rules.Recipient
import app.waftmail.features.compose.rules.ReplyFields
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.stores.app
import app.waftmail.ui.Avatar
import app.waftmail.ui.DateText
import app.waftmail.ui.Field
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Keys
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.Notice
import app.waftmail.ui.ProviderIcon
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.Unfolding
import app.waftmail.ui.colors
import app.waftmail.ui.listed
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlin.math.roundToInt

/** The head of the message. The people that fit what is typed cover the page below their field, without moving it. */
@Composable
fun ComposeFields(model: ComposeModel) {
    val people = remember(model) { PeopleFields(model) }
    val lookup = model.lookup
    val room = LocalRoom.current
    Layout(listOf({ Column { Head(model, people) } }, { Suggestions(lookup) }), Modifier.zIndex(1f)) { (fields, suggestions), constraints ->
        val head = fields.first().measure(constraints)
        val list = suggestions.firstOrNull()?.measure(constraints.copy(minHeight = room.height.roundToPx(), maxHeight = Constraints.Infinity))
        layout(constraints.maxWidth, head.height) {
            head.place(0, 0)
            val row = people.rows[lookup.field]?.takeIf { it.isAttached }
            val own = coordinates
            if (row != null && own != null) list?.place(0, own.localPositionOf(row).y.toInt() + row.size.height, 1f)
        }
    }
}

/** Who the message goes to and comes from, and what it is about. */
@Composable
private fun Head(model: ComposeModel, all: PeopleFields) {
    model.failure?.let { FailureNote(it) }
    RecipientRow(model, Field.To, all, shaking(model.shakes)) {
        Icon(
            R.drawable.ic_person_add, Modifier.pressable(corner = 22.dp, onClick = model::pickContacts).padding(horizontal = 6.dp), 22.dp, colors.brand, str(R.string.choose_from_contacts),
        )
    }
    val notice = model.notice
    if (notice != null && model.kind == Kind.Reply) Notice(R.drawable.ic_reply, words(notice), Modifier.padding(horizontal = 16.dp, vertical = 10.dp), isWarning = true)
    Favourites(model)
    CopiesAndSender(model, all)
    FieldRow(null) {
        Field(
            model.input(Field.Subject), str(R.string.subject),
            Modifier.weight(1f).onFocusChanged { if (it.isFocused) model.didFocus(Field.Subject) else model.didBlur(Field.Subject) },
            16.5.sp, Semibold, keyboard = Keys.sentences(ImeAction.Next), focus = model.requester(Field.Subject), placeholderColor = colors.ink3,
        ) { model.focus(Field.Body) }
    }
}

/** A line of the message's head: what it is, what is in it, and a hairline below. */
@Composable
internal fun FieldRow(label: String?, modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    val line = colors.hairline
    Row(
        modifier.padding(horizontal = 20.dp).drawBehind { drawLine(line, Offset(0f, size.height), Offset(size.width, size.height), 0.5.dp.toPx()) }
            .fillMaxWidth().heightIn(min = 47.dp).padding(vertical = 12.dp),
        Arrangement.spacedBy(8.dp),
    ) {
        if (label != null) Text(label, size = 16.5.sp, color = colors.ink3, lines = 1)
        content()
    }
}

/** A small shake of the head whenever [count] goes up. */
@Composable
private fun shaking(count: Int): Modifier {
    val way = remember { Animatable(0f) }
    LaunchedEffect(count) {
        if (count == 0) return@LaunchedEffect
        way.animateTo(0f, keyframes {
            durationMillis = 5 * 68
            listOf(-7f, 6f, -4f, 2f).forEachIndexed { at, x -> x at 68 * (at + 1) using LinearEasing }
        })
    }
    return Modifier.offset { IntOffset((way.value * density).roundToInt(), 0) }
}

/** What [ReplyFields] noticed about who the answer goes to. */
@Composable
internal fun words(notice: ReplyFields.Notice): String = when (notice) {
    is ReplyFields.Notice.Elsewhere -> str(R.string.the_original_sender_is_this_message, notice.sender, notice.targets.listed)
    ReplyFields.Notice.Unknown -> str(R.string.the_reply_address_for_this_older)
}

/** An earlier attempt to send the message went wrong. */
@Composable
private fun FailureNote(failure: ComposeFailure) {
    val date = DateText.full(failure.date)
    val words = if (failure.detail.isEmpty()) str(R.string.not_sent_your_draft_is_still, date) else str(R.string.not_sent_your_draft_is_still_2, date, failure.detail)
    Notice(R.drawable.ic_error, words, Modifier.padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 10.dp), isWarning = true)
}

// People written to often

/** The people written to most, for a message that goes to nobody yet. */
@Composable
private fun Favourites(model: ComposeModel) {
    val people = model.lookup.favourites
    if (people.isEmpty()) return
    val isShown = !model.showsAllFields && model[Field.To].isEmpty() && model.typed(Field.To).isEmpty() && (model.focus == null || model.focus == Field.To)
    val line = colors.hairline
    fun pick(person: Recipient) {
        Haptic.tick()
        model.add(listOf(person), Field.To)
        model.focus(if (HtmlText.trimmed(model.subject).isEmpty()) Field.Subject else Field.Body)
    }
    Unfolding(isShown) {
        Row(
            Modifier.drawBehind { drawLine(line, Offset(20.dp.toPx(), size.height), Offset(size.width - 20.dp.toPx(), size.height), 0.5.dp.toPx()) }
                .fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 11.dp, end = 20.dp, top = 12.dp, bottom = 13.dp),
            Arrangement.spacedBy(2.dp),
        ) {
            for (person in people) {
                Column(
                    Modifier.width(70.dp).pressable(scale = 0.94f, onClick = { pick(person) }).clearAndSetSemantics { contentDescription = person.title },
                    Arrangement.spacedBy(7.dp), Alignment.CenterHorizontally,
                ) {
                    Avatar(person.name, person.email, size = 52.dp)
                    val first = person.title.split(if (person.name.isEmpty()) '@' else ' ').first { it.isNotEmpty() }
                    Text(first, Modifier.widthIn(max = 66.dp), 13.sp, color = colors.ink2, lines = 1, align = TextAlign.Center)
                }
            }
        }
    }
}

// Copies and the sender

@Composable
private fun CopiesAndSender(model: ComposeModel, all: PeopleFields) {
    val isOpen = model.showsAllFields
    val open = animateFloatAsState(if (isOpen) 1f else 0f, Motion.standard())
    if (!isOpen) return Folded(model, all)
    Unfolding({ open.value }, closed = 47.dp) {
        Column {
            RecipientRow(model, Field.Cc, all)
            RecipientRow(model, Field.Bcc, all)
            Sender(model)
        }
    }
}

/** What is folded, in one line. A person that is dropped on it gets a copy. */
@Composable
private fun Folded(model: ComposeModel, all: PeopleFields) {
    val target = rememberPersonTarget(all, Field.Cc) {}
    FieldRow(
        str(R.string.cc_bcc),
        Modifier.dragAndDropTarget(::bringsWords, target).pressable(scale = 1f, label = str(R.string.shows_cc_bcc_and_from)) { model.showsAllFields = true },
    ) {
        val account = model.account ?: return@FieldRow
        Text(
            str(R.string.from_2, account.email), Modifier.weight(1f).align(Alignment.CenterVertically), 14.sp, color = colors.ink3, lines = 1, align = TextAlign.End,
            overflow = TextOverflow.MiddleEllipsis,
        )
    }
}

@Composable
private fun Sender(model: ComposeModel) {
    val account = model.account
    val menu = rememberMenu(300.dp) {
        for (other in app.accounts) {
            item(other.email, detail = if (other.canSend) app.name(other) else text(R.string.receive_only), isChecked = other.id == model.accountId) { model.setAccount(other.id) }
        }
    }
    val words = str(R.string.from_2, account?.email.orEmpty())
    FieldRow(str(R.string.from), Modifier.pressable(scale = 1f, onClick = menu::open).clearAndSetSemantics { contentDescription = words }) {
        Row(menu.anchor.weight(1f), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
            if (account != null) {
                ProviderIcon(account.provider, email = account.email, size = 20.dp)
                Text(account.email, Modifier.weight(1f), 16.5.sp, lines = 1, overflow = TextOverflow.MiddleEllipsis)
            }
            Icon(R.drawable.ic_unfold_more, size = 18.dp, tint = colors.ink3)
        }
    }
}
