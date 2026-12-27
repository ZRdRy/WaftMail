package app.waftmail.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment

/**
 * While the display stands half open, like a laptop, a page on one half can have something on the other.
 * [bar]: under the hand, what faces the reader has its buttons, in the place of those of the page below;
 * pressed up there, they would tilt it. [screen]: facing the reader, a page below shows what is found for
 * the words that are typed. The keyboard leaves no room for it.
 */
@Stable
class Deck {
    val bar = Slot()
    val screen = Slot()

    @Stable
    class Slot {
        private var content by mutableStateOf<(@Composable () -> Unit)?>(null)

        /** Puts [content] there for as long as the caller is on the screen. */
        @Composable
        fun Take(content: @Composable () -> Unit) {
            val latest by rememberUpdatedState(content)
            DisposableEffect(this) {
                val own: @Composable () -> Unit = { latest() }
                this@Slot.content = own
                onDispose { if (this@Slot.content === own) this@Slot.content = null }
            }
        }

        /** What stands there, or else what is there anyway. */
        @Composable
        internal fun Show(own: @Composable () -> Unit = {}) =
            AnimatedContent(content, transitionSpec = { fadeIn(Motion.quick()) togetherWith fadeOut(Motion.quick()) }, contentAlignment = Alignment.BottomCenter, contentKey = { it != null }) {
                (it ?: own)()
            }
    }
}

/** `null` unless the display stands like that. */
val LocalDeck = compositionLocalOf<Deck?> { null }

/** The buttons at the bottom of a page, which make room for those of what stands upright above it. */
@Composable
fun OnDeck(own: @Composable () -> Unit) = LocalDeck.current?.bar?.Show(own) ?: own()
