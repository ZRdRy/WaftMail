package app.waftmail.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldDecorator
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import kotlinx.coroutines.delay

/** What a field asks of the keyboard. */
object Keys {
    /** Words as they are: a name, a key, an address of a server. */
    fun plain(action: ImeAction = ImeAction.Done, type: KeyboardType = KeyboardType.Text) =
        KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = type, imeAction = action)

    fun email(action: ImeAction = ImeAction.Next) = latin(action, KeyboardType.Email)
    fun password(action: ImeAction = ImeAction.Done) = plain(action, KeyboardType.Password)
    fun address(action: ImeAction = ImeAction.Next) = latin(action, KeyboardType.Uri)

    /** A keyboard for Chinese or Japanese would make words out of the letters of an address. */
    private fun latin(action: ImeAction, type: KeyboardType) = plain(action, type).copy(hintLocales = LocaleList("en"))

    fun names(action: ImeAction = ImeAction.Done) = KeyboardOptions(KeyboardCapitalization.Words, imeAction = action)
    fun sentences(action: ImeAction = ImeAction.Default) = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = action)
}

/** A keyboard for Chinese or Japanese has wide signs where an address needs others, above all one with real keys. */
private const val WIDE = "＠。．：／－＿＋"
private const val NARROW = "@..:/-_+"
private val AddressKeys = setOf(KeyboardType.Email, KeyboardType.Uri)
private val ForAddresses = InputTransformation {
    for (at in 0 until length) {
        val sign = WIDE.indexOf(charAt(at))
        if (sign >= 0) replace(at, at + 1, NARROW.substring(sign, sign + 1))
    }
}

/**
 * A place to type, without a look of its own. [label] is what it is called where its placeholder does not say so;
 * [inset]: the space above and below the words, which comes into view with them; [isRevealed]: a secret can be read.
 */
@Composable
fun Field(
    state: TextFieldState, placeholder: String, modifier: Modifier = Modifier, size: TextUnit = 17.sp, weight: FontWeight = FontWeight.Normal,
    color: Color = colors.ink, keyboard: KeyboardOptions = KeyboardOptions.Default, isSecret: Boolean = false, isEnabled: Boolean = true,
    lines: TextFieldLineLimits = TextFieldLineLimits.SingleLine, focus: FocusRequester? = null, label: String = placeholder, isMono: Boolean = false,
    lineSpacing: Float = 0f, placeholderColor: Color = colors.ink4, input: InputTransformation? = null, inset: Dp = 0.dp, isRevealed: Boolean = false,
    onAction: (() -> Unit)? = null,
) {
    val style = textStyle(size, weight, isMono = isMono, lineSpacing = lineSpacing, color = color)
    val brand = colors.brand
    val own = modifier.then(if (focus == null) Modifier else Modifier.focusRequester(focus)).semantics { contentDescription = label }
    val action = onAction?.let { act -> KeyboardActionHandler { act() } }
    val decorator = TextFieldDecorator { inner ->
        Box(Modifier.padding(vertical = inset), if (lines == TextFieldLineLimits.SingleLine) Alignment.CenterStart else Alignment.TopStart) {
            if (state.text.isEmpty()) {
                val unsaid = if (label == placeholder) Modifier.semantics { hideFromAccessibility() } else Modifier
                Text(placeholder, unsaid, size, weight, placeholderColor, lines = if (lines == TextFieldLineLimits.SingleLine) 1 else 3, lineSpacing = lineSpacing)
            }
            inner()
        }
    }
    CompositionLocalProvider(LocalTextSelectionColors provides remember(brand) { TextSelectionColors(brand, brand.copy(alpha = 0.28f)) }) {
        if (isSecret) {
            BasicSecureTextField(
                state, own, isEnabled, inputTransformation = input, textStyle = style, keyboardOptions = keyboard, onKeyboardAction = action,
                cursorBrush = SolidColor(brand), decorator = decorator, textObfuscationMode = if (isRevealed) TextObfuscationMode.Visible else TextObfuscationMode.RevealLastTyped,
            )
        } else {
            BasicTextField(
                state, own, isEnabled, inputTransformation = input ?: ForAddresses.takeIf { keyboard.keyboardType in AddressKeys }, textStyle = style,
                keyboardOptions = keyboard, onKeyboardAction = action, lineLimits = lines, cursorBrush = SolidColor(brand), decorator = decorator,
            )
        }
    }
}

/** Takes the keyboard as soon as what it is on has come up, so that nothing is in its way. */
@Composable
fun FocusRequester.RequestSoon(after: Long = 320, isWanted: Boolean = true) {
    if (isWanted) LaunchedEffect(this) {
        delay(after)
        runCatching { requestFocus() }
    }
}

/** A field in a cell of a group. */
@Composable
fun FieldCell(
    state: TextFieldState, placeholder: String, modifier: Modifier = Modifier, keyboard: KeyboardOptions = KeyboardOptions.Default, isSecret: Boolean = false,
    isEnabled: Boolean = true, focus: FocusRequester? = null, title: String? = null, isMono: Boolean = false, trailing: (@Composable () -> Unit)? = null,
    onAction: (() -> Unit)? = null,
) {
    Row(
        modifier.fillMaxWidth().heightIn(min = 52.dp).padding(start = 16.dp, end = if (trailing == null) 16.dp else 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        if (title != null) Text(title, lines = 1)
        Field(state, placeholder, Modifier.weight(1f), keyboard = keyboard, isSecret = isSecret, isEnabled = isEnabled, focus = focus, label = title ?: placeholder, isMono = isMono, inset = 14.dp, onAction = onAction)
        trailing?.invoke()
    }
}

/** The round field above a list that is searched. */
@Composable
fun SearchField(state: TextFieldState, placeholder: String, modifier: Modifier = Modifier, focus: FocusRequester? = null, onGo: () -> Unit = {}) {
    Row(
        modifier.fillMaxWidth().heightIn(min = 42.dp).background(colors.wash, CircleShape).padding(start = 13.dp, end = 4.dp),
        Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
    ) {
        Icon(R.drawable.ic_search, size = 20.dp, tint = colors.ink3)
        Field(state, placeholder, Modifier.weight(1f), keyboard = Keys.plain(ImeAction.Search), focus = focus, placeholderColor = colors.ink3, inset = 9.dp, onAction = onGo)
        if (state.text.isNotEmpty()) BarIcon(R.drawable.ic_cancel_fill, str(R.string.clear), width = 36.dp, height = 36.dp, iconSize = 19.dp, tint = colors.ink4) { state.clearText() }
    }
}
