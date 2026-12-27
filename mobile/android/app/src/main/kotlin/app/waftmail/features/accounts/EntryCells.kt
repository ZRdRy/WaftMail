package app.waftmail.features.accounts

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.system.Clipboard
import app.waftmail.ui.BarIcon
import app.waftmail.ui.Field
import app.waftmail.ui.Icon
import app.waftmail.ui.Keys
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text

/** The fields of the forms that add, repair and back up mailboxes, for moving between them. */
enum class EntryField {
    Address, Secret, Incoming, IncomingPort, Outgoing, OutgoingPort, LoginName,
    Folder, User, WebPassword, Passphrase, MailboxName, SenderName,
}

/** What is typed, as words. Words from elsewhere leave the cursor behind them. */
var TextFieldState.words: String
    get() = text.toString()
    set(value) {
        if (!text.contentEquals(value)) setTextAndPlaceCursorAtEnd(value)
    }

/** The field of a form the user types in, and the way to another one. */
@Stable
class EntryFocus internal constructor(private val manager: FocusManager, private val onLeave: (EntryField) -> Unit) {
    var current: EntryField? = null
        private set

    /** It may only just be on its way onto the page. */
    internal var wanted by mutableStateOf<EntryField?>(null)

    /** `null` puts the keyboard away. */
    fun goTo(field: EntryField?) {
        wanted = field
        if (field == null) manager.clearFocus()
    }

    internal fun changed(field: EntryField, isFocused: Boolean) {
        if (isFocused) {
            current = field
        } else if (current == field) {
            current = null
            onLeave(field)
        }
    }
}

@Composable
fun rememberEntryFocus(onLeave: (EntryField) -> Unit = {}): EntryFocus {
    val latest by rememberUpdatedState(onLeave)
    val manager = LocalFocusManager.current
    return remember(manager) { EntryFocus(manager) { latest(it) } }
}

@Composable
private fun Modifier.entry(field: EntryField, focus: EntryFocus): Modifier {
    val requester = remember { FocusRequester() }
    val isWanted = focus.wanted == field
    LaunchedEffect(isWanted) {
        if (!isWanted) return@LaunchedEffect
        withFrameNanos {}
        runCatching { requester.requestFocus() }
        focus.wanted = null
    }
    return focusRequester(requester).onFocusChanged { focus.changed(field, it.isFocused) }
}

// The labels in front of the fields

/** The labels of a page stand in one column. Most languages need more room for them than Chinese does. */
@Stable
class LabelColumn {
    var width by mutableIntStateOf(0)
}

private val LocalLabelColumn = compositionLocalOf<LabelColumn?> { null }

/** The labels of the fields in [content] take the width of the longest. */
@Composable
fun SharedLabels(content: @Composable () -> Unit) = CompositionLocalProvider(LocalLabelColumn provides remember { LabelColumn() }, content = content)

/** A cell with a label in front and something to fill in. A tap anywhere on it starts typing. */
@Composable
fun EntryCell(label: String, field: EntryField, focus: EntryFocus, content: @Composable RowScope.() -> Unit) =
    LabelledRow(label, Modifier.pointerInput(field) { detectTapGestures { focus.goTo(field) } }, content)

@Composable
fun LabelledRow(label: String, modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    val column = LocalLabelColumn.current ?: remember { LabelColumn() }
    Row(modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Text(
            label,
            Modifier.clearAndSetSemantics {}.layout { words, _ ->
                val own = words.maxIntrinsicWidth(Constraints.Infinity)
                if (own > column.width) column.width = own
                val width = column.width.coerceIn(88.sp.roundToPx(), 122.sp.roundToPx())
                val placed = words.measure(Constraints(maxWidth = width))
                layout(width, placed.height) { placed.place(0, 0) }
            },
            lines = 1,
        )
        content()
    }
}

/** What is asked for: which keyboard it takes, and what a password manager may fill in. */
enum class EntryKind(val content: ContentType?) {
    Name(null), Address(ContentType.EmailAddress), User(ContentType.Username), Host(null), Machine(null);

    fun keys(action: ImeAction): KeyboardOptions = when (this) {
        Name -> KeyboardOptions(KeyboardCapitalization.Words, imeAction = action)
        Address, User -> Keys.email(action)
        Host -> Keys.address(action)
        Machine -> Keys.plain(action)
    }
}

/** The field itself, for a cell with more in it. */
@Composable
fun RowScope.EntryInput(
    label: String, state: TextFieldState, prompt: String, field: EntryField, focus: EntryFocus, kind: EntryKind = EntryKind.Machine,
    action: ImeAction = ImeAction.Next, keys: KeyboardOptions = kind.keys(action), onAction: (() -> Unit)? = null,
) = Field(
    state, prompt, Modifier.weight(1f).entry(field, focus).semantics { kind.content?.let { contentType = it } },
    keyboard = keys, label = label, inset = 14.dp, onAction = onAction,
)

@Composable
fun EntryTextCell(
    label: String, state: TextFieldState, prompt: String, field: EntryField, focus: EntryFocus, kind: EntryKind = EntryKind.Machine,
    action: ImeAction = ImeAction.Next, onAction: () -> Unit,
) = EntryCell(label, field, focus) { EntryInput(label, state, prompt, field, focus, kind, action, onAction = onAction) }

// Passwords

/**
 * A field for a password or a code: hidden, with an eye to check what was typed, and a button that pastes
 * what was copied on the way here. [isKnown]: a password manager may have it. [another]: one more way to
 * fill it in, while it is empty.
 */
@Composable
fun SecretCell(
    label: String, state: TextFieldState, prompt: String, field: EntryField, focus: EntryFocus, clipboard: ClipboardWatch? = null, isKnown: Boolean = true,
    action: ImeAction = ImeAction.Done, another: (@Composable () -> Unit)? = null, onAction: () -> Unit,
) {
    var isRevealed by remember { mutableStateOf(false) }
    val isEmpty = state.text.isEmpty()
    if (isEmpty) isRevealed = false
    if (clipboard != null) {
        val isInFront = LocalWindowInfo.current.isWindowFocused
        LaunchedEffect(isInFront) { if (isInFront) clipboard.look() }
    }
    EntryCell(label, field, focus) {
        Field(
            state, prompt, Modifier.weight(1f).entry(field, focus).semantics { if (isKnown) contentType = ContentType.Password },
            keyboard = Keys.password(action), isSecret = true, label = label, inset = 14.dp, isRevealed = isRevealed, onAction = onAction,
        )
        if (clipboard != null && clipboard.hasNews) {
            Text(
                str(R.string.paste),
                Modifier.pressable {
                    Clipboard.read()?.let { state.words = it.trim() }
                    clipboard.forget()
                }.background(colors.brand, CircleShape).padding(horizontal = 13.dp, vertical = 6.dp),
                14.sp, Semibold, Color.White, lines = 1,
            )
        } else if (!isEmpty) {
            BarIcon(
                if (isRevealed) R.drawable.ic_visibility_off else R.drawable.ic_visibility, if (isRevealed) str(R.string.hide_password) else str(R.string.show_password),
                width = 34.dp, iconSize = 21.dp, tint = colors.ink3,
            ) { isRevealed = !isRevealed }
        } else {
            another?.invoke()
        }
    }
}

/**
 * Notices when something was copied outside this page: on the page of the mail service, or in another app.
 * It looks at when that was, never at what it is.
 */
@Stable
class ClipboardWatch(
    /** What was copied before this page opened counts as well. */
    includingEarlier: Boolean = false,
) {
    private var seen = if (includingEarlier) null else Clipboard.stamp
    var hasNews by mutableStateOf(false)
        private set

    fun look() {
        val stamp = Clipboard.stamp
        hasNews = stamp != null && stamp != seen
    }

    fun forget() {
        seen = Clipboard.stamp
        hasNews = false
    }
}

// The address

/** The address a form asks for: what is typed is in [input], the rest in the draft. */
@Stable
class AddressEntry {
    val input = TextFieldState()
    private var rest by mutableStateOf(AddressDraft())

    var draft: AddressDraft
        get() = rest.copy(text = input.words)
        set(value) {
            rest = value
            input.words = value.text
        }
}

/** What stands before the "@" and, behind it, the service's domains to choose from. */
@Composable
fun AddressCell(entry: AddressEntry, focus: EntryFocus, onAction: () -> Unit) {
    val draft = entry.draft
    val suffix = draft.suffix
    val label = str(R.string.word_address)
    EntryCell(label, EntryField.Address, focus) {
        EntryInput(label, entry.input, if (suffix == null) "name@example.com" else str(R.string.username), EntryField.Address, focus, EntryKind.Address, onAction = onAction)
        if (suffix != null) {
            val menu = rememberMenu {
                for (domain in draft.domains) item("@$domain", isChecked = domain == suffix) { entry.draft = entry.draft.at(domain) }
                line()
                item(text(R.string.other_domain)) {
                    entry.draft = entry.draft.writtenOut()
                    focus.goTo(EntryField.Address)
                }
            }
            ChoiceMark("@$suffix", str(R.string.email_domain), suffix, menu.anchor, menu::open)
        }
    }
}

/** A value behind a field that is chosen from a menu. A screen reader says what it is, [label], and what is chosen, [state]. */
@Composable
fun ChoiceMark(value: String?, label: String, state: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Row(
        modifier.pressable(onClick = onClick).clearAndSetSemantics {
            contentDescription = label
            stateDescription = state
        }.heightIn(min = 44.dp).padding(start = 6.dp),
        Arrangement.spacedBy(2.dp), Alignment.CenterVertically,
    ) {
        if (value != null) Text(value, color = colors.ink2, lines = 1, hasEvenDigits = true)
        Icon(R.drawable.ic_unfold_more, size = 18.dp, tint = colors.ink2)
    }
}
