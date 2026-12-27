package app.waftmail.features.settings

import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.waftmail.R
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.app
import app.waftmail.ui.Cell
import app.waftmail.ui.CellValue
import app.waftmail.ui.Field
import app.waftmail.ui.Haptic
import app.waftmail.ui.Keys
import app.waftmail.ui.LocalPage
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Mark
import app.waftmail.ui.Segments
import app.waftmail.ui.Text
import app.waftmail.ui.Unfolding
import app.waftmail.ui.colors
import app.waftmail.ui.marked
import app.waftmail.ui.plural
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import kotlin.reflect.KMutableProperty0
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.dropWhile
import kotlinx.coroutines.launch

/** What the tiles before the rows are filled with. */
object TileColor {
    val Grey = Color(0xff8a8f9c)
    val Red = Color(0xffe5484d)
    val Blue = Color(0xff2f74f0)
    val Green = Color(0xff16a34a)
    val Amber = Color(0xffe08a0c)
    val Teal = Color(0xff0d9488)
    val Violet = Color(0xff7c5ce0)
    val Sky = Color(0xff2f9fe0)
}

/** A row that leads to another page of the settings. */
@Composable
fun PageCell(title: String, page: SettingsPage, value: String? = null, icon: (@Composable () -> Unit)? = null) = PageCell(title, Route.Settings(page), value, icon = icon)

/** On the first page the row is marked while what it leads to stands beside it. [problem] takes the place of [detail]. */
@Composable
fun PageCell(title: String, route: Route, value: String? = null, detail: String? = null, problem: String? = null, icon: (@Composable () -> Unit)? = null) {
    val root = Route.Settings(SettingsPage.Root)
    val here = LocalPage.current
    val router = app.router
    val isOpen = here == root && router.isSideBySide && router.writing == null && (router.opened.firstOrNull()?.route ?: Route.Settings(SettingsPage.General)) == route
    val place = remember { BringIntoViewRequester() }
    // It may have been opened from elsewhere, such as the search.
    LaunchedEffect(isOpen) { if (isOpen) place.bringIntoView() }
    Cell(
        title, problem ?: detail, Modifier.bringIntoViewRequester(place).marked(isOpen), detailColor = if (problem != null) colors.amber else colors.ink3, icon = icon,
        // General shows beside the first page without having been opened.
        onClick = { router.push(route, here ?: root) },
    ) { CellValue(value) }
}

/** A row that does something, or leads out of the app. */
@Composable
fun ActionCell(title: String, isEnabled: Boolean = true, onClick: () -> Unit, trailing: (@Composable RowScope.() -> Unit)? = null) =
    Cell(title, color = if (isEnabled) colors.brandText else colors.ink4, isEnabled = isEnabled, onClick = onClick, trailing = trailing)

/** A row whose value is chosen from a menu. [shown]: what it says is chosen, where that is not the name of the choice. */
@Composable
fun <T> ChoiceCell(title: String, choices: List<Pair<T, String>>, chosen: T, shown: String? = null, onChoose: (T) -> Unit) {
    val menu = rememberMenu {
        for ((value, name) in choices) item(name, isChecked = value == chosen) {
            Haptic.tick()
            if (value != chosen) onChoose(value)
        }
    }
    Cell(title, onClick = menu::open) { Box(menu.anchor) { CellValue(shown ?: choices.firstOrNull { it.first == chosen }?.second, Mark.Choice) } }
}

/** A row that is a few choices beside each other. */
@Composable
fun <T> SegmentCell(choices: List<Pair<T, String>>, chosen: T, onChoose: (T) -> Unit) = Box(Modifier.heightIn(min = 52.dp).padding(horizontal = 16.dp, vertical = 9.dp)) {
    Segments(choices.map { it.second }, choices.indexOfFirst { it.first == chosen }) { onChoose(choices[it].first) }
}

/** Leads to the page of the AI service: back to it if this one was opened from there. */
@Composable
fun AiHintCell() {
    val here = LocalPage.current
    ActionCell(str(R.string.set_up_the_ai_service_first), onClick = {
        val ai = Route.Settings(SettingsPage.Ai)
        val path = app.router.path
        if (here != null && path.getOrNull(path.lastIndexOf(here) - 1) == ai) app.router.close(here) else app.router.push(ai)
    }) { CellValue() }
}

/** A row that is there for as long as there is a [value]. It goes on showing the last one while it closes. */
@Composable
fun <T : Any> UnfoldingFor(value: T?, content: @Composable (T) -> Unit) {
    val last = remember { Last<T>() }
    if (value != null) last.value = value
    val shown = last.value
    Unfolding(value != null) { if (shown != null) content(shown) }
}

private class Last<T>(var value: T? = null)

// Fields

enum class FieldKind {
    /** The name of somebody or something. */
    Words,

    /** Written as it is: an address, the name of a model. In Latin letters, whichever keyboard the user has. */
    Machine,

    /** Never shown. */
    Secret,
}

/**
 * A text field behind its name. What is typed goes to [text] at once; [onEnd] runs when editing ends.
 * [isKept]: there is a secret already, for which dots stand.
 */
@Composable
fun TitledField(
    title: String, text: KMutableProperty0<String>, placeholder: String, kind: FieldKind = FieldKind.Machine, isKept: Boolean = false,
    focus: FocusRequester = remember { FocusRequester() }, trailing: (@Composable () -> Unit)? = null, onNext: (() -> Unit)? = null, onEnd: () -> Unit = {},
) {
    val typed = rememberTyped(text)
    val keyboard = LocalFocusManager.current
    val action = if (onNext == null) ImeAction.Done else ImeAction.Next
    Row(
        Modifier.pointerInput(Unit) { detectTapGestures { focus.requestFocus() } }.fillMaxWidth().heightIn(min = 52.dp)
            .padding(start = 16.dp, end = if (trailing == null) 16.dp else 6.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Text(title, Modifier.widthIn(min = with(LocalDensity.current) { 88.sp.toDp() }).semantics { hideFromAccessibility() }, lines = 1)
        Field(
            typed, if (isKept) "••••••••••••" else placeholder,
            Modifier.weight(1f).onEditEnd {
                text.set(typed.text.toString())
                onEnd()
            },
            keyboard = when (kind) {
                FieldKind.Words -> Keys.names(action)
                FieldKind.Machine -> Keys.plain(action, KeyboardType.Ascii)
                FieldKind.Secret -> Keys.password(action)
            },
            isSecret = kind == FieldKind.Secret, focus = focus, label = if (isKept) str(R.string.a_key_is_saved_entering_a) else title,
            placeholderColor = if (isKept) colors.ink else colors.ink4, inset = 14.dp, onAction = { onNext?.invoke() ?: keyboard.clearFocus() },
        )
        trailing?.invoke()
    }
}

/** Text of several lines: a signature, a rule, a wish. */
@Composable
fun TextCell(title: String, text: KMutableProperty0<String>, placeholder: String, focus: FocusRequester? = null, onEnd: () -> Unit = {}) {
    val typed = rememberTyped(text)
    Field(
        typed, placeholder,
        Modifier.fillMaxWidth().heightIn(min = 70.dp).padding(horizontal = 16.dp, vertical = 12.dp).onEditEnd {
            text.set(typed.text.toString())
            onEnd()
        },
        16.sp, keyboard = Keys.sentences(), lines = TextFieldLineLimits.MultiLine(2), focus = focus, label = title, lineSpacing = 3.5f,
    )
}

/** A text that is kept with the settings: a moment after the last key, and when editing ends. */
@Composable
fun LongTextCell(title: String, saved: String, placeholder: String, limit: Int, onSave: (String) -> Unit) {
    val text = remember { LongText(saved, limit) }
    val now by rememberUpdatedState(saved)
    val save by rememberUpdatedState(onSave)
    fun keep() {
        if (text.kept != now) save(text.kept)
    }
    // Changed by something else on the page.
    LaunchedEffect(saved) { if (saved != text.kept) text.words = saved }
    LaunchedEffect(text.words) {
        delay(400)
        keep()
    }
    Column {
        TextCell(title, text::words, placeholder, onEnd = ::keep)
        if (text.isTooLong) Text(plural(R.plurals.up_to_characters_the_rest_wont, limit, limit), Modifier.padding(start = 16.dp, end = 16.dp, bottom = 12.dp), 13.sp, color = colors.danger)
    }
}

private class LongText(first: String, private val limit: Int) {
    var words by mutableStateOf(first)
    val isTooLong get() = words.length > limit

    /** Only this much is ever used. */
    val kept get() = words.take(limit)
}

/** The field for a text that something else may change as well. */
@Composable
private fun rememberTyped(text: KMutableProperty0<String>): TextFieldState {
    val latest by rememberUpdatedState(text)
    val typed = remember { TextFieldState(text.get()) }
    LaunchedEffect(typed) {
        var known = typed.text.toString()
        coroutineScope {
            launch {
                snapshotFlow { typed.text.toString() }.collect {
                    known = it
                    latest.set(it)
                }
            }
            launch { snapshotFlow { latest.get() }.collect { if (it != known) typed.setTextAndPlaceCursorAtEnd(it) } }
        }
    }
    return typed
}

/** Runs [act] when a field is no longer edited: the keyboard was closed or went elsewhere, the field is gone, or the app left the screen. */
@Composable
fun Modifier.onEditEnd(act: () -> Unit = {}): Modifier {
    val latest by rememberUpdatedState(act)
    var isEdited by remember { mutableStateOf(false) }
    val room = LocalRoom.current
    val focus = LocalFocusManager.current
    if (isEdited) LaunchedEffect(room) {
        snapshotFlow { room.keyboard() > 0 }.dropWhile { !it }.collectLatest { isThere ->
            // It also goes for a moment while the window changes its shape.
            delay(600)
            if (!isThere) focus.clearFocus()
        }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { if (isEdited) latest() }
    DisposableEffect(Unit) { onDispose { if (isEdited) latest() } }
    return onFocusChanged {
        if (isEdited && !it.isFocused) latest()
        isEdited = it.isFocused
    }
}
