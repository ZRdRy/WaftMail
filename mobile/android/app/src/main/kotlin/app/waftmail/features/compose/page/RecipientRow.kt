package app.waftmail.features.compose.page

import android.content.ClipData
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Point
import android.graphics.RectF
import android.graphics.Typeface
import android.text.TextPaint
import android.text.TextUtils
import android.view.View
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitLongPressOrCancellation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.mimeTypes
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.message.RecipientLookup
import app.waftmail.features.compose.rules.Recipient
import app.waftmail.stores.app
import app.waftmail.system.Clipboard
import app.waftmail.ui.Avatar
import app.waftmail.ui.Field
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Keys
import app.waftmail.ui.Medium
import app.waftmail.ui.Motion
import app.waftmail.ui.Palette
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.tappable
import app.waftmail.ui.text
import kotlinx.coroutines.flow.drop

/** What the fields for people share. */
internal class PeopleFields(private val model: ComposeModel) {
    /** Where they stand, for the suggestions below them. */
    val rows = HashMap<Field, LayoutCoordinates>()

    /** Who is on the way from one to another. */
    var carried: Pair<Recipient, Field>? = null

    /** Takes what was dropped or pasted there: somebody from another field, or addresses from anywhere. */
    fun take(words: String, field: Field): Boolean {
        val (person, from) = carried ?: return model.lookup.paste(words, field)
        if (from != field) {
            model.remove(person, from)
            model.add(listOf(person), field)
        }
        return true
    }
}

/** The people a message goes to, and the field to add more. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun RecipientRow(model: ComposeModel, field: Field, all: PeopleFields, modifier: Modifier = Modifier, trailing: @Composable () -> Unit = {}) {
    val lookup = model.lookup
    val state = model.input(field)
    val name = when (field) {
        Field.Cc -> str(R.string.cc)
        Field.Bcc -> str(R.string.bcc)
        else -> str(R.string.to_3)
    }
    var isOver by remember { mutableStateOf(false) }
    val target = rememberPersonTarget(all, field) { isOver = it }
    LaunchedEffect(model, field) {
        snapshotFlow { state.text.toString() to (state.composition != null) }.drop(1).collect { (words, isChoosing) -> if (model.focus == field) lookup.didType(words, field, isChoosing) }
    }
    FieldRow(
        name,
        modifier.onPlaced { all.rows[field] = it }.dragAndDropTarget(::bringsWords, target)
            .background(if (isOver) colors.brandSoft else colors.brandSoft.copy(alpha = 0f), RoundedCornerShape(12.dp))
            .pointerInput(model, field) { detectTapGestures { model.focus(field) } },
    ) {
        TokenFlow(if (model.focus == field || state.text.isNotEmpty()) 64.dp else 20.dp, Modifier.weight(1f)) {
            for (person in model[field]) key(person.id) {
                Token(person, correct = { lookup.correct(person, field) }, carry = { all.carried = person to field }) { model.remove(person, field) }
            }
            Field(
                state, "",
                Modifier.contentReceiver { content ->
                    content.consume { item -> item.text?.let { all.take(it.toString(), field) } == true }
                }.onPreviewKeyEvent { event ->
                    val last = model[field].lastOrNull()
                    if (event.key != Key.Backspace || state.text.isNotEmpty() || last == null) return@onPreviewKeyEvent false
                    if (event.type == KeyEventType.KeyDown) model.remove(last, field)
                    true
                }.onFocusChanged {
                    if (it.isFocused) {
                        model.didFocus(field)
                    } else if (model.focus == field) {
                        model.didBlur(field)
                        lookup.didLeave(field)
                    }
                },
                16.5.sp, keyboard = Keys.email(), focus = model.requester(field), label = name,
            ) { lookup.didReturn(field) }
        }
        trailing()
    }
}

/** One person the message goes to. Held, it can be taken to another field. */
@Composable
private fun Token(person: Recipient, correct: () -> Unit, carry: () -> Unit, remove: () -> Unit) {
    val isBad = !person.isSendable
    val color = if (isBad) colors.danger else colors.brandText
    val menu = rememberMenu(if (isBad) 300.dp else 252.dp) {
        heading(person.email)
        if (isBad) {
            item(if (person.lacksEnding) text(R.string.no_ending_like_com_tap_to) else text(R.string.incomplete_address_tap_to_fix), R.drawable.ic_edit, onClick = correct)
        } else {
            item(text(R.string.copy_address), R.drawable.ic_content_copy) {
                Clipboard.put(person.email)
                Haptic.success()
            }
        }
        item(text(R.string.remove_2), R.drawable.ic_close, isDestructive = true, onClick = remove)
    }
    val grown = remember { Animatable(0.8f) }
    LaunchedEffect(Unit) { grown.animateTo(1f, Motion.quick()) }
    val spoken = if (person.name.isEmpty()) person.email else "${person.name}, ${person.email}"
    val state = if (isBad) str(R.string.incomplete_address) else ""
    val view = LocalView.current
    val palette = colors
    val latest by rememberUpdatedState(carry)
    Row(
        menu.anchor.graphicsLayer {
            scaleX = grown.value
            scaleY = grown.value
            alpha = (grown.value - 0.8f) * 5
        }
            .pointerInput(person) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    if (awaitLongPressOrCancellation(down.id) == null) return@awaitEachGesture
                    val clip = ClipData.newPlainText(person.title, person.email)
                    if (!view.startDragAndDrop(clip, NameCard(view, person.title, palette), null, 0)) return@awaitEachGesture
                    Haptic.hold()
                    latest()
                }
            }
            .pressable(corner = 15.dp, onClick = menu::open).background(if (isBad) colors.dangerSoft else colors.brandSoft, CircleShape)
            .heightIn(min = 30.dp).padding(start = if (isBad) 9.dp else 4.dp, end = 11.dp)
            .clearAndSetSemantics {
                contentDescription = spoken
                stateDescription = state
            },
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        if (isBad) Icon(R.drawable.ic_error, size = 18.dp, tint = color) else Avatar(person.name, person.email, size = 22.dp)
        Text(person.title, size = 15.sp, weight = Medium, color = color, lines = 1, overflow = TextOverflow.MiddleEllipsis)
    }
}

/**
 * Tokens in rows, and the field in what is left of the last one. With less than [fieldWidth] for it, or than
 * what is typed needs, it goes to a row of its own. The tokens are a little higher than the line they stand
 * in, so that a row with one is no higher than an empty one.
 */
@Composable
private fun TokenFlow(fieldWidth: Dp, modifier: Modifier, content: @Composable () -> Unit) = Layout(content, modifier) { views, constraints ->
    val width = constraints.maxWidth
    val gap = 6.dp.roundToPx()
    val tokens = views.dropLast(1).map { it.measure(Constraints(maxWidth = width)) }
    // A field of one line is as high as its letters, whatever its width.
    val line = views.last().maxIntrinsicHeight(width)
    val step = maxOf(line, (tokens.maxOfOrNull { it.height } ?: 0) + gap)
    var x = 0
    var y = 0
    val places = tokens.map { token ->
        if (x > 0 && x + token.width > width) {
            x = 0
            y += step
        }
        (x to y).also { x += token.width + gap }
    }
    if (x > 0 && x + maxOf(fieldWidth.roundToPx(), views.last().maxIntrinsicWidth(line)) > width) {
        x = 0
        y += step
    }
    val field = views.last().measure(Constraints.fixedWidth(width - x))
    layout(width, y + line) {
        tokens.forEachIndexed { at, token -> token.place(places[at].first, places[at].second + (line - token.height) / 2) }
        field.place(x, y + (line - field.height) / 2)
    }
}

// Taking people from one field to another

/** The name on its way, above the finger. */
private class NameCard(view: View, name: String, private val colors: Palette) : View.DragShadowBuilder(view) {
    private val unit = view.resources.displayMetrics.density
    private val edge = 12 * unit
    private val words = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 15 * unit
        typeface = Typeface.create(Typeface.DEFAULT, 500, false)
        color = colors.brandText.toArgb()
    }
    private val name = TextUtils.ellipsize(name, words, 240 * unit, TextUtils.TruncateAt.MIDDLE).toString()
    private val card = RectF(0f, 0f, words.measureText(this.name) + 28 * unit, 36 * unit)

    override fun onProvideShadowMetrics(size: Point, touch: Point) {
        size.set((card.width() + 2 * edge).toInt(), (card.height() + 2 * edge).toInt())
        touch.set(size.x / 2, size.y - 1)
    }

    override fun onDrawShadow(canvas: Canvas) {
        canvas.translate(edge, edge)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        paint.color = colors.raised.toArgb()
        paint.setShadowLayer(8 * unit, 0f, 3 * unit, 0x40101a38)
        canvas.drawRoundRect(card, card.height() / 2, card.height() / 2, paint)
        canvas.drawText(name, 14 * unit, 23.5f * unit, words)
    }
}

/** Something that may have an address in it. */
internal fun bringsWords(event: DragAndDropEvent): Boolean = event.mimeTypes().any { it.startsWith("text/") }

/** Takes what is dropped on the row of a field. [over] says whether something is held above it. */
@Composable
internal fun rememberPersonTarget(all: PeopleFields, field: Field, over: (Boolean) -> Unit): DragAndDropTarget = remember(all, field) {
    object : DragAndDropTarget {
        override fun onEntered(event: DragAndDropEvent) {
            Haptic.tick()
            over(true)
        }

        override fun onExited(event: DragAndDropEvent) = over(false)

        override fun onEnded(event: DragAndDropEvent) {
            over(false)
            all.carried = null
        }

        override fun onDrop(event: DragAndDropEvent): Boolean {
            val words = event.toAndroidDragEvent().clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(app.context) ?: return false
            return all.take(words.toString(), field)
        }
    }
}

// Suggestions

/** The people that fit what is typed. */
@Composable
internal fun Suggestions(lookup: RecipientLookup) {
    if (lookup.suggestions.isEmpty()) return
    Column(Modifier.background(composePaper).pointerInput(Unit) { detectTapGestures {} }) {
        for (suggestion in lookup.suggestions) key(suggestion.person.id) { SuggestionRow(suggestion) { lookup.pick(suggestion) } }
    }
}

@Composable
private fun SuggestionRow(suggestion: RecipientLookup.Suggestion, onClick: () -> Unit) = Row(
    Modifier.tappable(onClick = onClick).fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 20.dp, vertical = 9.dp),
    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
) {
    val person = suggestion.person
    if (suggestion.isCompletion) {
        Box(Modifier.size(32.dp), Alignment.Center) { Icon(R.drawable.ic_alternate_email, size = 21.dp, tint = colors.brand) }
        Text(person.email, lines = 1, overflow = TextOverflow.MiddleEllipsis)
    } else {
        Avatar(person.name, person.email, size = 32.dp)
        PersonName(person)
    }
}

/** A name with the address below it. */
@Composable
internal fun PersonName(person: Recipient, modifier: Modifier = Modifier) = Column(modifier.semantics(mergeDescendants = true) {}, Arrangement.spacedBy(2.dp)) {
    Text(person.title, lines = 1, overflow = TextOverflow.MiddleEllipsis)
    if (person.name.isNotEmpty()) Text(person.email, size = 13.sp, color = colors.ink3, lines = 1, overflow = TextOverflow.MiddleEllipsis)
}
