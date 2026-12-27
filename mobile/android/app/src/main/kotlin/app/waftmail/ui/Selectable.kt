package app.waftmail.ui

import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.semantics.clearAndSetSemantics

/** The keys of a keyboard came last, and no finger or mouse since. */
var areKeysUsed = false

/** Text to select and to copy from. That takes a finger or a mouse: the keys that go from button to button pass it by. */
@Composable
fun Selectable(modifier: Modifier = Modifier, content: @Composable () -> Unit) =
    SelectionContainer(modifier.focusProperties { canFocus = !areKeysUsed }, content)

/** For what is there but not in view: neither a key nor a screen reader comes to it. */
fun Modifier.outOfReach() = clearAndSetSemantics {}.focusProperties { canFocus = false }
